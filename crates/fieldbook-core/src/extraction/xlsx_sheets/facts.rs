//! Package-level inspection, size accounting, observed semantic ZIP boundary, and
//! bounded shared-string preflight for `xlsx-sheets@1`.
//!
//! **Rules.** Pure: operates only on in-memory byte slices (`&[u8]`). Never opens files,
//! sockets, or processes; never follows external links; never semantically reads macros,
//! drawings, embeddings, or charts.

use std::cell::RefCell;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::rc::Rc;

use zip::ZipArchive;

use crate::extraction::ExtractError;

/// Maximum original workbook size in bytes (32 MiB).
pub const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum total inflated bytes across all ZIP entries (256 MiB).
pub const MAX_UNPACKED: u64 = 256 * 1024 * 1024;
/// Maximum non-empty cells read across the workbook (5,000,000).
pub const MAX_CELLS: u64 = 5_000_000;
/// Maximum total data rows across all worksheets (100,000).
pub const MAX_DATA_ROWS: u32 = 100_000;
/// Maximum window files across the workbook (9,999).
pub const MAX_WINDOWS: u32 = 9_999;
/// Maximum columns in any worksheet (1,024).
pub const MAX_COLUMNS: u32 = 1_024;
/// Maximum UTF-8 bytes in a single normalized cell (1 MiB).
pub const MAX_CELL_TEXT_BYTES: usize = 1024 * 1024;
/// Maximum total emitted UTF-8 bytes across all windows (32 MiB).
pub const MAX_OUTPUT_BYTES: u64 = 32 * 1024 * 1024;

/// Compound File Binary Format header (`.xls` or password-protected Office container).
const CFBF_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
/// ZIP local file header magic (`PK\x03\x04`).
const ZIP_LOCAL_MAGIC: [u8; 4] = *b"PK\x03\x04";
/// ZIP empty archive EOCD magic (`PK\x05\x06`).
const ZIP_EMPTY_MAGIC: [u8; 4] = *b"PK\x05\x06";

/// Reason a file was refused as not a readable `.xlsx`/`.xlsm` workbook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkbookRefusal {
    /// An old `.xls` workbook or a password-protected compound file.
    OldFormat,
    /// A binary `.xlsb` workbook.
    Binary,
    /// Not a readable OOXML workbook package.
    Unreadable,
}

const REFUSAL_SENTENCES: [(WorkbookRefusal, &str); 3] = [
    (
        WorkbookRefusal::OldFormat,
        "an old .xls workbook, or one that has a password; in Excel, remove the password and save a copy as .xlsx (or as CSV UTF-8)",
    ),
    (
        WorkbookRefusal::Binary,
        "a binary .xlsb workbook; in Excel, save a copy as .xlsx (or as CSV UTF-8)",
    ),
    (
        WorkbookRefusal::Unreadable,
        "not a workbook this method can read; in Excel, save a copy as .xlsx (or as CSV UTF-8)",
    ),
];

impl WorkbookRefusal {
    /// The canonical user-facing refusal sentence.
    #[must_use]
    pub const fn sentence(self) -> &'static str {
        let mut i = 0;
        while i < REFUSAL_SENTENCES.len() {
            if REFUSAL_SENTENCES[i].0 as u8 == self as u8 {
                return REFUSAL_SENTENCES[i].1;
            }
            i += 1;
        }
        REFUSAL_SENTENCES[2].1
    }
}

/// Resource bounds enforced while inspecting and extracting a workbook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Maximum original file size in bytes.
    pub bytes: u64,
    /// Maximum total unpacked bytes across all ZIP entries and decoded shared strings.
    pub unpacked: u64,
    /// Maximum total cells (and shared-string entries) across the workbook.
    pub cells: u64,
    /// Maximum total data rows across all worksheets.
    pub data_rows: u32,
    /// Maximum total windows across all worksheets.
    pub windows: u32,
    /// Maximum columns in any row.
    pub columns: u32,
    /// Maximum UTF-8 bytes in any single cell.
    pub cell_text_bytes: usize,
    /// Maximum total emitted UTF-8 bytes across all windows.
    pub output_bytes: u64,
}

impl Limits {
    /// Default production bounds for `xlsx-sheets@1`.
    pub const DEFAULT: Self = Self {
        bytes: MAX_BYTES,
        unpacked: MAX_UNPACKED,
        cells: MAX_CELLS,
        data_rows: MAX_DATA_ROWS,
        windows: MAX_WINDOWS,
        columns: MAX_COLUMNS,
        cell_text_bytes: MAX_CELL_TEXT_BYTES,
        output_bytes: MAX_OUTPUT_BYTES,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Package-level facts extracted from the workbook ZIP before cell reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// Whether `xl/workbook.xml` sets `<calcPr calcMode="manual">`.
    pub calc_manual: bool,
    /// Whether any ZIP entry resides under `xl/externalLinks/` (case-insensitive).
    pub external_links: bool,
}

/// Byte span of a ZIP entry's local header and compressed payload in the archive buffer.
#[derive(Debug, Clone)]
pub(crate) struct EntrySpan {
    pub name: String,
    pub header_start: u64,
    pub data_end: u64,
}

/// Recorded semantic ZIP reads observed across first-party and dependency reads.
#[derive(Debug, Default, Clone)]
pub struct SemanticReadLog {
    /// Entry names whose payload bytes were read semantically (in first-seen order).
    pub entries_read: Vec<String>,
    /// Any disallowed entry names whose payload bytes were touched.
    pub disallowed_reads: Vec<String>,
}

/// Shared observer handle for semantic ZIP reads.
pub type SemanticObserver = Rc<RefCell<SemanticReadLog>>;

/// Whether a ZIP entry path is permitted for semantic reading.
///
/// Semantic extraction may read only package relationships, workbook metadata,
/// shared strings, styles, and worksheet XML parts. Macros, external links,
/// drawings, embeddings, media, charts, and ActiveX payloads are never allowed.
#[must_use]
pub fn is_semantically_allowed(entry_name: &str) -> bool {
    let norm = entry_name
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase();
    if norm.contains("vbaproject")
        || norm.starts_with("xl/externallinks/")
        || norm.starts_with("xl/embeddings/")
        || norm.starts_with("xl/drawings/")
        || norm.starts_with("xl/media/")
        || norm.starts_with("xl/charts/")
        || norm.starts_with("xl/chartsheets/")
        || norm.starts_with("xl/macrosheets/")
        || norm.starts_with("xl/activex/")
    {
        return false;
    }
    norm == "[content_types].xml"
        || norm == "_rels/.rels"
        || norm == "xl/_rels/workbook.xml.rels"
        || norm == "xl/workbook.xml"
        || norm == "xl/sharedstrings.xml"
        || norm == "xl/styles.xml"
        || norm.ends_with("/_rels/workbook.xml.rels")
        || norm.ends_with("/workbook.xml")
        || norm.ends_with("/sharedstrings.xml")
        || norm.ends_with("/styles.xml")
        || (norm.starts_with("xl/worksheets/") && norm.ends_with(".xml"))
        || (norm.contains("/worksheets/") && norm.ends_with(".xml"))
}

/// A `Read + Seek` wrapper over in-memory ZIP bytes that observes and allowlists
/// every semantic ZIP entry read through the boundary.
///
/// Pure `Seek` operations (including `stream_position()` and `zip`'s header-consistency
/// cursor restores) expose zero bytes and are never rejected; enforcement happens strictly
/// in `Read::read` before returning any bytes.
pub(crate) struct ObservedZipReader<'a> {
    cursor: Cursor<&'a [u8]>,
    spans: Vec<EntrySpan>,
    dir_start: u64,
    observer: SemanticObserver,
}

impl<'a> ObservedZipReader<'a> {
    /// Builds an observed semantic reader from indexed ZIP entry spans and the
    /// archive's central-directory start offset.
    pub(crate) fn new(
        bytes: &'a [u8],
        spans: Vec<EntrySpan>,
        dir_start: u64,
        observer: SemanticObserver,
    ) -> Self {
        Self {
            cursor: Cursor::new(bytes),
            spans,
            dir_start,
            observer,
        }
    }

    fn record_span(&mut self, idx: usize) -> io::Result<()> {
        let name = &self.spans[idx].name;
        let mut log = self.observer.borrow_mut();
        if !log.entries_read.iter().any(|e| e == name) {
            log.entries_read.push(name.clone());
        }
        if !is_semantically_allowed(name) {
            if !log.disallowed_reads.iter().any(|e| e == name) {
                log.disallowed_reads.push(name.clone());
            }
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("disallowed semantic ZIP read: {name}"),
            ));
        }
        Ok(())
    }

    /// Checks whether a non-empty read over `[start, end)` touches any indexed ZIP entry.
    ///
    /// - The 8-byte CFBF magic probe at `[0, 8)` is exempt so an archive whose entry 0 is
    ///   disallowed can still be identified as a ZIP container; reading past byte 8 into
    ///   entry 0's local header or into its payload `[data_start, data_end)` is checked.
    /// - For every entry, overlapping `[header_start, data_end)` (both local header and
    ///   compressed payload) records the entry and refuses disallowed parts before any
    ///   bytes are copied out.
    fn check_read_range(&mut self, start: u64, end: u64) -> io::Result<()> {
        // `calamine::Xlsx::new` probes `[0, 8)` for CFBF magic before opening the ZIP.
        if start == 0 && end <= 8 {
            return Ok(());
        }
        for idx in 0..self.spans.len() {
            let span = &self.spans[idx];
            if start < span.data_end && end > span.header_start {
                self.record_span(idx)?;
            }
        }
        Ok(())
    }
}

impl Read for ObservedZipReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let start = self.cursor.position();
        let file_len = self.cursor.get_ref().len() as u64;
        let end = start.saturating_add(buf.len() as u64);

        // `ZipArchive::new` locates the EOCD by reading a tail window `[file_len - 1024, file_len)`
        // (up to 1024 bytes). When the central directory + EOCD is shorter than 1024 bytes, that
        // window starts before `dir_start` solely to scan for the EOCD signature at `>= dir_start`.
        // Mask bytes below `dir_start` to zeroes so zero entry bytes are ever returned.
        const EOCD_SCAN_WINDOW: u64 = 1024;
        if start < self.dir_start
            && end > self.dir_start
            && end == file_len
            && start == file_len.saturating_sub(EOCD_SCAN_WINDOW)
        {
            let masked_len = usize::try_from(self.dir_start - start).unwrap_or(buf.len());
            let masked = masked_len.min(buf.len());
            let read_len = self.cursor.read(buf)?;
            let zero_len = masked.min(read_len);
            buf[..zero_len].fill(0);
            return Ok(read_len);
        }

        self.check_read_range(start, end)?;
        self.cursor.read(buf)
    }
}

impl Seek for ObservedZipReader<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.cursor.seek(pos)
    }
}

/// Indexed ZIP metadata gathered during accounting + package inspection.
pub(crate) struct ScannedPackage {
    pub facts: Facts,
    pub spans: Vec<EntrySpan>,
    pub dir_start: u64,
    pub shared_strings_entry: Option<String>,
}

/// Inspects a workbook's container, inflates every entry once for size accounting,
/// and reads `xl/workbook.xml` through the observed semantic boundary.
pub fn scan(bytes: &[u8], ext: &str, limits: &Limits) -> Result<Facts, ExtractError> {
    let observer = Rc::new(RefCell::new(SemanticReadLog::default()));
    let pkg = scan_with_observer(bytes, ext, limits, &observer)?;
    Ok(pkg.facts)
}

/// Full package scan returning indexed ZIP spans and the exact shared-strings entry name
/// while recording all semantic reads into `observer`.
pub(crate) fn scan_with_observer(
    bytes: &[u8],
    ext: &str,
    limits: &Limits,
    observer: &SemanticObserver,
) -> Result<ScannedPackage, ExtractError> {
    let len = u64::try_from(bytes.len()).map_err(|_| ExtractError::TooLarge { bytes: u64::MAX })?;
    if len > limits.bytes {
        return Err(ExtractError::TooLarge { bytes: len });
    }

    if ext.eq_ignore_ascii_case("xls") || bytes.starts_with(&CFBF_MAGIC) {
        return Err(ExtractError::NotWorkbook(WorkbookRefusal::OldFormat));
    }

    if ext.eq_ignore_ascii_case("xlsb") {
        return Err(ExtractError::NotWorkbook(WorkbookRefusal::Binary));
    }

    if !(bytes.starts_with(&ZIP_LOCAL_MAGIC) || bytes.starts_with(&ZIP_EMPTY_MAGIC)) {
        return Err(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable));
    }

    // 1. Accounting pass: validate ZIP container, locate parts, collect entry payload spans,
    //    and inflate every entry once into a discard buffer (never trusting declared sizes).
    let mut accounting_zip = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
    let dir_start = accounting_zip.central_directory_start();

    let mut rels_entry: Option<String> = None;
    let mut spans: Vec<EntrySpan> = Vec::with_capacity(accounting_zip.len());
    let mut total_unpacked: u64 = 0;
    let mut scratch = [0u8; 8192];

    for i in 0..accounting_zip.len() {
        // Record raw payload span before inflating.
        {
            let raw = accounting_zip
                .by_index_raw(i)
                .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
            let name = raw
                .name()
                .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?
                .into_owned();
            let norm = name.replace('\\', "/");
            if norm.eq_ignore_ascii_case("_rels/.rels") {
                rels_entry = Some(name.clone());
            }
            let header_start = raw.header_start();
            let compressed_size = raw.compressed_size();
            if let Some(data_start) = raw.data_start() {
                let data_end = data_start.saturating_add(compressed_size);
                spans.push(EntrySpan {
                    name,
                    header_start,
                    data_end,
                });
            }
        }

        // Size-accounting inflation: real inflated bytes only, never declared size.
        let mut entry = accounting_zip
            .by_index(i)
            .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
        loop {
            let n = entry.read(&mut scratch).map_err(|err| {
                if err.kind() == io::ErrorKind::InvalidData
                    && err.to_string().contains("declared uncompressed size")
                {
                    ExtractError::TooLarge {
                        bytes: limits.unpacked.saturating_add(1),
                    }
                } else {
                    ExtractError::NotWorkbook(WorkbookRefusal::Unreadable)
                }
            })?;
            if n == 0 {
                break;
            }
            total_unpacked = total_unpacked
                .checked_add(n as u64)
                .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
            if total_unpacked > limits.unpacked {
                return Err(ExtractError::TooLarge {
                    bytes: total_unpacked,
                });
            }
        }
    }

    // Resolve the exact workbook path and `xl_path` directory via `_rels/.rels` (matching
    // `calamine::Xlsx::read_package_relationships`), falling back to `xl/workbook.xml`.
    let reader = ObservedZipReader::new(bytes, spans.clone(), dir_start, Rc::clone(observer));
    let mut sem_zip = ZipArchive::new(reader)
        .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;

    let target_wb_path = if let Some(rels_name) = &rels_entry {
        let mut rels_file = sem_zip
            .by_name(rels_name)
            .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
        let mut rels_bytes = Vec::new();
        read_bounded(&mut rels_file, limits.unpacked, &mut rels_bytes)?;
        let rels_xml = std::str::from_utf8(&rels_bytes)
            .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
        office_document_target(rels_xml).unwrap_or_else(|| "xl/workbook.xml".to_owned())
    } else {
        "xl/workbook.xml".to_owned()
    };

    let xl_dir = match target_wb_path.rfind('/') {
        Some(idx) => &target_wb_path[..=idx],
        None => "",
    };
    let expected_ss_path = format!("{xl_dir}sharedStrings.xml");
    let expected_ext_prefix = format!("{xl_dir}externallinks/").to_ascii_lowercase();

    let mut workbook_entry: Option<String> = None;
    let mut shared_strings_entry: Option<String> = None;
    let mut external_links = false;
    for span in &spans {
        let norm = span.name.replace('\\', "/");
        let norm_trimmed = norm.trim_start_matches('/');
        if norm_trimmed.eq_ignore_ascii_case(&target_wb_path) {
            workbook_entry = Some(span.name.clone());
        }
        if norm_trimmed.eq_ignore_ascii_case(&expected_ss_path) {
            shared_strings_entry = Some(span.name.clone());
        }
        let lower = norm_trimmed.to_ascii_lowercase();
        if lower.starts_with(&expected_ext_prefix) || lower.starts_with("xl/externallinks/") {
            external_links = true;
        }
    }

    let Some(wb_name) = workbook_entry else {
        return Err(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable));
    };

    // 2. Semantic read of the exact workbook XML part through the observed semantic boundary.
    let mut wb_file = sem_zip
        .by_name(&wb_name)
        .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
    let mut wb_bytes = Vec::new();
    read_bounded(&mut wb_file, limits.unpacked, &mut wb_bytes)?;
    let wb_xml = std::str::from_utf8(&wb_bytes)
        .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
    let calc_manual = calc_mode(wb_xml);

    Ok(ScannedPackage {
        facts: Facts {
            calc_manual,
            external_links,
        },
        spans,
        dir_start,
        shared_strings_entry,
    })
}

fn read_bounded<R: Read>(
    reader: &mut R,
    max_bytes: u64,
    out: &mut Vec<u8>,
) -> Result<(), ExtractError> {
    let mut buf = [0u8; 8192];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
        if n == 0 {
            break;
        }
        let next_len = (out.len() as u64)
            .checked_add(n as u64)
            .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
        if next_len > max_bytes {
            return Err(ExtractError::TooLarge { bytes: next_len });
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(())
}

/// Bounded shared-string preflight executed through the observed semantic ZIP boundary
/// before `calamine::Xlsx::new` is called.
///
/// Validates `uniqueCount`, actual `<si>` count, per-string decoded byte length, total
/// decoded bytes, and checked `max(declared, actual) * size_of::<String>() + decoded_bytes`
/// without ever allocating from `uniqueCount`.
pub(crate) fn preflight_shared_strings(
    bytes: &[u8],
    pkg: &ScannedPackage,
    limits: &Limits,
    observer: &SemanticObserver,
) -> Result<(), ExtractError> {
    let Some(ss_name) = &pkg.shared_strings_entry else {
        return Ok(());
    };

    let reader =
        ObservedZipReader::new(bytes, pkg.spans.clone(), pkg.dir_start, Rc::clone(observer));
    let mut sem_zip = ZipArchive::new(reader)
        .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
    let mut file = sem_zip
        .by_name(ss_name)
        .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;

    preflight_shared_strings_reader(&mut file, limits)
}

/// Streams and validates a `sharedStrings.xml` payload with bounded buffers.
pub(crate) fn preflight_shared_strings_reader<R: Read>(
    reader: &mut R,
    limits: &Limits,
) -> Result<(), ExtractError> {
    let mut state = SstPreflight::new(limits);
    let mut chunk = [0u8; 8192];
    let mut utf8_carry = [0u8; 4];
    let mut carry_len = 0usize;

    loop {
        let n = reader
            .read(&mut chunk)
            .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
        if n == 0 {
            if carry_len > 0 {
                return Err(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable));
            }
            break;
        }

        // Combine any incomplete UTF-8 sequence from the previous chunk with the new bytes.
        let mut combined = Vec::with_capacity(carry_len + n);
        combined.extend_from_slice(&utf8_carry[..carry_len]);
        combined.extend_from_slice(&chunk[..n]);
        carry_len = 0;

        let valid_str = match std::str::from_utf8(&combined) {
            Ok(s) => s,
            Err(err) => {
                if err.error_len().is_some() {
                    return Err(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable));
                }
                let valid_up_to = err.valid_up_to();
                let rem = &combined[valid_up_to..];
                if rem.len() > 4 {
                    return Err(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable));
                }
                utf8_carry[..rem.len()].copy_from_slice(rem);
                carry_len = rem.len();
                // Safety: `from_utf8` verified `0..valid_up_to` is valid UTF-8.
                std::str::from_utf8(&combined[..valid_up_to])
                    .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?
            }
        };

        state.feed(valid_str)?;
    }

    state.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum XmlScanState {
    Text,
    Tag,
    Comment,
    Cdata,
    Pi,
}

struct SstPreflight<'a> {
    limits: &'a Limits,
    state: XmlScanState,
    buf: String,
    in_quote: Option<u8>,
    saw_sst: bool,
    declared_unique: Option<u64>,
    actual_count: u64,
    in_si: bool,
    in_rph: bool,
    in_t: bool,
    current_si_bytes: usize,
    total_decoded_bytes: u64,
    entity_buf: Option<String>,
}

const MAX_TAG_BUF_BYTES: usize = 64 * 1024;
const MAX_ENTITY_LEN: usize = 32;

impl<'a> SstPreflight<'a> {
    fn new(limits: &'a Limits) -> Self {
        Self {
            limits,
            state: XmlScanState::Text,
            buf: String::new(),
            in_quote: None,
            saw_sst: false,
            declared_unique: None,
            actual_count: 0,
            in_si: false,
            in_rph: false,
            in_t: false,
            current_si_bytes: 0,
            total_decoded_bytes: 0,
            entity_buf: None,
        }
    }

    fn check_memory_budget(&self) -> Result<(), ExtractError> {
        let count_max = self.declared_unique.unwrap_or(0).max(self.actual_count);
        let vec_overhead = count_max
            .checked_mul(std::mem::size_of::<String>() as u64)
            .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
        let projected = vec_overhead
            .checked_add(self.total_decoded_bytes)
            .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
        if projected > self.limits.unpacked {
            return Err(ExtractError::TooLarge { bytes: projected });
        }
        Ok(())
    }

    fn push_decoded_bytes(&mut self, add: usize) -> Result<(), ExtractError> {
        if !(self.in_si && self.in_t && !self.in_rph) {
            return Ok(());
        }
        let next_si = self
            .current_si_bytes
            .checked_add(add)
            .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
        if next_si > self.limits.cell_text_bytes {
            return Err(ExtractError::TooLarge {
                bytes: next_si as u64,
            });
        }
        self.current_si_bytes = next_si;

        let next_total = self
            .total_decoded_bytes
            .checked_add(add as u64)
            .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
        if next_total > self.limits.unpacked {
            return Err(ExtractError::TooLarge { bytes: next_total });
        }
        self.total_decoded_bytes = next_total;
        self.check_memory_budget()
    }

    fn feed(&mut self, text: &str) -> Result<(), ExtractError> {
        for ch in text.chars() {
            match self.state {
                XmlScanState::Text => {
                    if let Some(ent) = &mut self.entity_buf {
                        if ch == ';' {
                            let decoded_len = decode_entity_utf8_len(ent)?;
                            self.entity_buf = None;
                            self.push_decoded_bytes(decoded_len)?;
                        } else if ch == '<' || ent.len() >= MAX_ENTITY_LEN {
                            return Err(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable));
                        } else {
                            ent.push(ch);
                        }
                    } else if ch == '<' {
                        self.buf.clear();
                        self.in_quote = None;
                        self.state = XmlScanState::Tag;
                    } else if ch == '&' {
                        self.entity_buf = Some(String::new());
                    } else {
                        self.push_decoded_bytes(ch.len_utf8())?;
                    }
                }
                XmlScanState::Tag => {
                    if let Some(q) = self.in_quote {
                        if ch as u32 == u32::from(q) {
                            self.in_quote = None;
                        }
                        self.push_tag_char(ch)?;
                    } else if ch == '"' || ch == '\'' {
                        self.in_quote = Some(ch as u8);
                        self.push_tag_char(ch)?;
                    } else if ch == '>' {
                        let tag = std::mem::take(&mut self.buf);
                        self.state = XmlScanState::Text;
                        self.handle_tag(&tag)?;
                    } else {
                        self.push_tag_char(ch)?;
                        if self.buf == "!--" {
                            self.buf.clear();
                            self.state = XmlScanState::Comment;
                        } else if self.buf == "![CDATA[" {
                            self.buf.clear();
                            self.state = XmlScanState::Cdata;
                        } else if self.buf == "?" {
                            self.buf.clear();
                            self.state = XmlScanState::Pi;
                        }
                    }
                }
                XmlScanState::Comment => {
                    self.buf.push(ch);
                    if self.buf.ends_with("-->") {
                        self.buf.clear();
                        self.state = XmlScanState::Text;
                    } else if self.buf.len() > 16 {
                        let keep = floor_char_boundary(&self.buf, self.buf.len() - 4);
                        self.buf.drain(..keep);
                    }
                }
                XmlScanState::Cdata => {
                    self.buf.push(ch);
                    if self.buf.ends_with("]]>") {
                        let content_len = self.buf.len() - 3;
                        self.push_decoded_bytes(content_len)?;
                        self.buf.clear();
                        self.state = XmlScanState::Text;
                    } else if self.buf.len() > 1024 {
                        let flush_to = floor_char_boundary(&self.buf, self.buf.len() - 4);
                        self.push_decoded_bytes(flush_to)?;
                        self.buf.drain(..flush_to);
                    }
                }
                XmlScanState::Pi => {
                    self.buf.push(ch);
                    if self.buf.ends_with("?>") {
                        self.buf.clear();
                        self.state = XmlScanState::Text;
                    } else if self.buf.len() > 16 {
                        let keep = floor_char_boundary(&self.buf, self.buf.len() - 4);
                        self.buf.drain(..keep);
                    }
                }
            }
        }
        Ok(())
    }

    fn push_tag_char(&mut self, ch: char) -> Result<(), ExtractError> {
        if self.buf.len() + ch.len_utf8() > MAX_TAG_BUF_BYTES {
            return Err(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable));
        }
        self.buf.push(ch);
        Ok(())
    }

    fn handle_tag(&mut self, raw: &str) -> Result<(), ExtractError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('!') {
            return Ok(());
        }
        let is_end = trimmed.starts_with('/');
        let is_self_closing = !is_end && trimmed.ends_with('/');
        let stripped = trimmed.strip_prefix('/').unwrap_or(trimmed);
        let inner = stripped.strip_suffix('/').unwrap_or(stripped).trim();
        let name_end = inner
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(inner.len());
        let full_name = &inner[..name_end];
        let local = full_name.rsplit(':').next().unwrap_or(full_name);
        let attrs = &inner[name_end..];

        if is_end {
            match local {
                "si" => {
                    self.in_si = false;
                    self.in_t = false;
                    self.in_rph = false;
                }
                "t" => self.in_t = false,
                "rPh" => self.in_rph = false,
                _ => {}
            }
            return Ok(());
        }

        match local {
            "sst" => {
                self.saw_sst = true;
                if let Some(uc_str) = find_attr(attrs, "uniqueCount") {
                    let uc = uc_str
                        .parse::<u64>()
                        .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
                    if uc > self.limits.cells {
                        return Err(ExtractError::TooLarge { bytes: uc });
                    }
                    self.declared_unique = Some(uc);
                    self.check_memory_budget()?;
                }
            }
            "si" => {
                self.actual_count = self
                    .actual_count
                    .checked_add(1)
                    .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
                if self.actual_count > self.limits.cells {
                    return Err(ExtractError::TooLarge {
                        bytes: self.actual_count,
                    });
                }
                self.current_si_bytes = 0;
                self.check_memory_budget()?;
                if !is_self_closing {
                    self.in_si = true;
                }
            }
            "t" if !is_self_closing => {
                self.in_t = true;
            }
            "rPh" if !is_self_closing => {
                self.in_rph = true;
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(self) -> Result<(), ExtractError> {
        if self.state != XmlScanState::Text || self.entity_buf.is_some() || !self.saw_sst {
            return Err(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable));
        }
        self.check_memory_budget()
    }
}

/// Returns the largest byte index `<= pos` that lies on a UTF-8 character boundary in `s`.
fn floor_char_boundary(s: &str, pos: usize) -> usize {
    let mut p = pos.min(s.len());
    while p > 0 && !s.is_char_boundary(p) {
        p -= 1;
    }
    p
}

/// Scans `_rels/.rels` for the `officeDocument` relationship target (matching `calamine`'s
/// `read_package_relationships`), normalized with `/` and no leading `/`.
fn office_document_target(rels_xml: &str) -> Option<String> {
    let bytes = rels_xml.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        while i < len && bytes[i] != b'<' {
            i += 1;
        }
        if i >= len {
            break;
        }
        i += 1;
        if i >= len {
            break;
        }
        if bytes[i..].starts_with(b"!--") {
            i += 3;
            while i + 2 < len && &bytes[i..i + 3] != b"-->" {
                i += 1;
            }
            i = (i + 3).min(len);
            continue;
        }
        if bytes[i] == b'?' || bytes[i] == b'!' || bytes[i] == b'/' {
            while i < len && bytes[i] != b'>' {
                i += 1;
            }
            if i < len {
                i += 1;
            }
            continue;
        }
        let name_start = i;
        while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'/' && bytes[i] != b'>' {
            i += 1;
        }
        let tag_name = rels_xml.get(name_start..i).unwrap_or("");
        let local = tag_name.rsplit(':').next().unwrap_or(tag_name);
        let attrs_start = i;
        let mut quote: Option<u8> = None;
        while i < len {
            let b = bytes[i];
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
                i += 1;
            } else if b == b'"' || b == b'\'' {
                quote = Some(b);
                i += 1;
            } else if b == b'>' {
                break;
            } else {
                i += 1;
            }
        }
        let attrs = rels_xml.get(attrs_start..i).unwrap_or("");
        if i < len {
            i += 1;
        }
        if local == "Relationship"
            && let Some(ty) = find_attr(attrs, "Type")
            && ty.ends_with("/officeDocument")
            && let Some(target) = find_attr(attrs, "Target")
        {
            let norm = target.replace('\\', "/");
            let trimmed = norm.trim_start_matches('/');
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn decode_entity_utf8_len(entity: &str) -> Result<usize, ExtractError> {
    match entity {
        "amp" | "lt" | "gt" | "quot" | "apos" => Ok(1),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            let hex = &entity[2..];
            let cp = u32::from_str_radix(hex, 16)
                .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
            let ch =
                char::from_u32(cp).ok_or(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
            Ok(ch.len_utf8())
        }
        _ if entity.starts_with('#') => {
            let dec = &entity[1..];
            let cp = dec
                .parse::<u32>()
                .map_err(|_| ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
            let ch =
                char::from_u32(cp).ok_or(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))?;
            Ok(ch.len_utf8())
        }
        _ => Err(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable)),
    }
}

/// Scans `xl/workbook.xml` without an XML crate and returns `true` when the first
/// element whose local name is `calcPr` has `calcMode="manual"`.
#[must_use]
pub fn calc_mode(xml: &str) -> bool {
    let bytes = xml.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        // Find next '<'.
        while i < len && bytes[i] != b'<' {
            i += 1;
        }
        if i >= len {
            break;
        }
        i += 1; // skip '<'
        if i >= len {
            break;
        }

        // Comment: <!-- ... -->
        if bytes[i..].starts_with(b"!--") {
            i += 3;
            while i + 2 < len {
                if &bytes[i..i + 3] == b"-->" {
                    i += 3;
                    break;
                }
                i += 1;
            }
            if i + 2 >= len {
                break;
            }
            continue;
        }

        // CDATA: <![CDATA[ ... ]]>
        if bytes[i..].starts_with(b"![CDATA[") {
            i += 8;
            while i + 2 < len {
                if &bytes[i..i + 3] == b"]]>" {
                    i += 3;
                    break;
                }
                i += 1;
            }
            if i + 2 >= len {
                break;
            }
            continue;
        }

        // Processing instruction: <? ... ?>
        if bytes[i] == b'?' {
            i += 1;
            while i + 1 < len {
                if &bytes[i..i + 2] == b"?>" {
                    i += 2;
                    break;
                }
                i += 1;
            }
            if i + 1 >= len {
                break;
            }
            continue;
        }

        // DOCTYPE or other declaration: <! ... > (may contain [...] internal subset).
        if bytes[i] == b'!' {
            i += 1;
            let mut bracket_depth: usize = 0;
            let mut quote: Option<u8> = None;
            while i < len {
                let b = bytes[i];
                i += 1;
                if let Some(q) = quote {
                    if b == q {
                        quote = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'[' {
                    bracket_depth = bracket_depth.saturating_add(1);
                } else if b == b']' {
                    bracket_depth = bracket_depth.saturating_sub(1);
                } else if b == b'>' && bracket_depth == 0 {
                    break;
                }
            }
            continue;
        }

        // Closing tag: </ ... >
        if bytes[i] == b'/' {
            while i < len && bytes[i] != b'>' {
                i += 1;
            }
            if i < len {
                i += 1;
            }
            continue;
        }

        // Start or empty-element tag: read tag name up to whitespace, '/', or '>'.
        let name_start = i;
        while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'/' && bytes[i] != b'>' {
            i += 1;
        }
        let tag_name = xml.get(name_start..i).unwrap_or("");
        let local_name = tag_name.rsplit(':').next().unwrap_or(tag_name);

        // Scan to the end of this tag, respecting quoted attribute values so '>' inside
        // an attribute value does not end the tag.
        let attrs_start = i;
        let mut quote: Option<u8> = None;
        while i < len {
            let b = bytes[i];
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
                i += 1;
            } else if b == b'"' || b == b'\'' {
                quote = Some(b);
                i += 1;
            } else if b == b'>' {
                break;
            } else {
                i += 1;
            }
        }
        let attrs_end = i;
        if i < len {
            i += 1; // skip '>'
        }

        if local_name == "calcPr" {
            let attrs = xml.get(attrs_start..attrs_end).unwrap_or("");
            return find_attr(attrs, "calcMode") == Some("manual");
        }
    }

    false
}

/// Scans XML attribute text (between tag name and `>` / `/>`) for an attribute matching
/// `target_local` (exact or prefixed) and returns its unquoted slice value.
fn find_attr<'a>(attrs: &'a str, target_local: &str) -> Option<&'a str> {
    let bytes = attrs.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        while i < len && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= len {
            break;
        }

        let name_start = i;
        while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        let attr_name = attrs.get(name_start..i)?;
        let attr_local = attr_name.rsplit(':').next().unwrap_or(attr_name);

        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len || bytes[i] != b'=' {
            continue;
        }
        i += 1; // skip '='
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            while i < len && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            continue;
        }
        i += 1;
        let val_start = i;
        while i < len && bytes[i] != quote {
            i += 1;
        }
        if i >= len {
            break;
        }
        let val = attrs.get(val_start..i)?;
        i += 1; // skip closing quote

        if attr_local == target_local {
            return Some(val);
        }
    }

    None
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
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    fn make_zip(entries: &[(&str, &[u8], CompressionMethod)]) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut zw = ZipWriter::new(Cursor::new(&mut buf));
            for &(name, data, method) in entries {
                let opts = SimpleFileOptions::default().compression_method(method);
                zw.start_file(name, opts).expect("start_file");
                zw.write_all(data).expect("write_all");
            }
            zw.finish().expect("finish");
        }
        buf
    }

    const MINIMAL_WB: &[u8] =
        br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets/></workbook>"#;

    #[test]
    fn an_xls_extension_is_old_format() {
        let bytes = make_zip(&[("xl/workbook.xml", MINIMAL_WB, CompressionMethod::Stored)]);
        assert_eq!(
            scan(&bytes, "xls", &Limits::DEFAULT),
            Err(ExtractError::NotWorkbook(WorkbookRefusal::OldFormat))
        );
    }

    #[test]
    fn a_compound_file_head_is_old_format_whatever_the_extension() {
        let mut bytes = vec![0u8; 512];
        bytes[..8].copy_from_slice(&CFBF_MAGIC);
        assert_eq!(
            scan(&bytes, "xlsx", &Limits::DEFAULT),
            Err(ExtractError::NotWorkbook(WorkbookRefusal::OldFormat))
        );
    }

    #[test]
    fn an_xlsb_extension_is_binary() {
        let bytes = make_zip(&[("xl/workbook.xml", MINIMAL_WB, CompressionMethod::Stored)]);
        assert_eq!(
            scan(&bytes, "xlsb", &Limits::DEFAULT),
            Err(ExtractError::NotWorkbook(WorkbookRefusal::Binary))
        );
    }

    #[test]
    fn text_named_xlsx_is_unreadable() {
        assert_eq!(
            scan(b"hello world, not a zip", "xlsx", &Limits::DEFAULT),
            Err(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))
        );
    }

    #[test]
    fn a_zip_without_a_workbook_part_is_unreadable() {
        let bytes = make_zip(&[("hello.txt", b"hi", CompressionMethod::Stored)]);
        assert_eq!(
            scan(&bytes, "xlsx", &Limits::DEFAULT),
            Err(ExtractError::NotWorkbook(WorkbookRefusal::Unreadable))
        );
    }

    #[test]
    fn more_than_32_mib_is_too_large() {
        let mut limits = Limits::DEFAULT;
        limits.bytes = 16;
        let bytes = vec![0u8; 17];
        assert_eq!(
            scan(&bytes, "xlsx", &limits),
            Err(ExtractError::TooLarge { bytes: 17 })
        );
    }

    #[test]
    fn a_zip_that_inflates_past_the_limit_is_too_large() {
        let zeros = vec![0u8; 2 * 1024 * 1024];
        let bytes = make_zip(&[
            ("xl/workbook.xml", MINIMAL_WB, CompressionMethod::Deflated),
            (
                "xl/worksheets/sheet1.xml",
                &zeros,
                CompressionMethod::Deflated,
            ),
        ]);
        let mut limits = Limits::DEFAULT;
        limits.unpacked = 1024 * 1024;
        let res = scan(&bytes, "xlsx", &limits);
        assert!(
            matches!(res, Err(ExtractError::TooLarge { .. })),
            "expected TooLarge, got {res:?}"
        );
    }

    #[test]
    fn a_lying_size_in_the_directory_is_not_trusted() {
        let zeros = vec![0u8; 2 * 1024 * 1024];
        let mut bytes = make_zip(&[
            ("xl/workbook.xml", MINIMAL_WB, CompressionMethod::Deflated),
            (
                "xl/worksheets/sheet1.xml",
                &zeros,
                CompressionMethod::Deflated,
            ),
        ]);
        // Corrupt the uncompressed size field in both the local header (offset +22) and
        // central directory header (offset +24) of `xl/worksheets/sheet1.xml` to lie as 10.
        let needle = b"xl/worksheets/sheet1.xml";
        let mut positions = Vec::new();
        for idx in 0..bytes.len().saturating_sub(needle.len()) {
            if &bytes[idx..idx + needle.len()] == needle {
                positions.push(idx);
            }
        }
        assert!(positions.len() >= 2, "expected local and central headers");
        // Local header: signature at pos - 30, uncompressed_size at local + 22 = pos - 8.
        let local_uncomp = positions[0] - 8;
        bytes[local_uncomp..local_uncomp + 4].copy_from_slice(&10u32.to_le_bytes());
        // Central directory header: signature at pos - 46, uncompressed_size at cd + 24 = pos - 22.
        let cd_uncomp = positions[1] - 22;
        bytes[cd_uncomp..cd_uncomp + 4].copy_from_slice(&10u32.to_le_bytes());

        let mut limits = Limits::DEFAULT;
        limits.unpacked = 1024 * 1024;
        let res = scan(&bytes, "xlsx", &limits);
        assert!(
            matches!(res, Err(ExtractError::TooLarge { .. })),
            "expected TooLarge, got {res:?}"
        );
    }

    #[test]
    fn external_link_parts_are_named() {
        let bytes = make_zip(&[
            ("xl/workbook.xml", MINIMAL_WB, CompressionMethod::Stored),
            (
                "xl/externalLinks/externalLink1.xml",
                b"<externalLink/>",
                CompressionMethod::Stored,
            ),
        ]);
        let facts = scan(&bytes, "xlsx", &Limits::DEFAULT).expect("scan");
        assert!(facts.external_links);
        assert!(!facts.calc_manual);
    }

    #[test]
    fn calc_manual_is_read() {
        let xml = r#"<workbook><calcPr calcId="191029" calcMode="manual"/></workbook>"#;
        assert!(calc_mode(xml));
    }

    #[test]
    fn calc_auto_is_not_manual() {
        let xml = r#"<workbook><calcPr calcId="191029" calcMode="auto"/></workbook>"#;
        assert!(!calc_mode(xml));
    }

    #[test]
    fn a_missing_calcpr_is_auto() {
        let xml = r#"<workbook><sheets/></workbook>"#;
        assert!(!calc_mode(xml));
    }

    #[test]
    fn a_prefixed_calcpr_is_read() {
        let xml = r#"<x:workbook><x:calcPr calcMode='manual'/></x:workbook>"#;
        assert!(calc_mode(xml));
    }

    #[test]
    fn calcpr_in_a_comment_or_cdata_is_ignored() {
        let xml = r#"<workbook><!-- <calcPr calcMode="manual"/> --><![CDATA[<calcPr calcMode="manual"/>]]><calcPr calcMode="auto"/></workbook>"#;
        assert!(!calc_mode(xml));
    }

    #[test]
    fn a_gt_inside_an_attribute_value_does_not_end_the_tag() {
        let xml = r#"<workbook><calcPr note="a > b" calcMode="manual"/></workbook>"#;
        assert!(calc_mode(xml));
    }

    #[test]
    fn observed_zip_reader_allows_seeks_at_disallowed_boundary_and_blocks_direct_reads() {
        let bytes = make_zip(&[
            (
                "xl/vbaProject.bin",
                b"VBA-AT-ZERO-PAYLOAD",
                CompressionMethod::Stored,
            ),
            ("xl/styles.xml", b"<styleSheet/>", CompressionMethod::Stored),
            (
                "xl/chartsheets/sheet1.xml",
                b"<chartsheet/>",
                CompressionMethod::Stored,
            ),
            ("xl/workbook.xml", MINIMAL_WB, CompressionMethod::Stored),
        ]);
        let mut archive = ZipArchive::new(Cursor::new(&bytes)).expect("valid zip");
        let dir_start = archive.central_directory_start();
        let mut spans = Vec::with_capacity(archive.len());
        let mut data_starts = Vec::with_capacity(archive.len());
        for i in 0..archive.len() {
            let raw = archive.by_index_raw(i).expect("raw entry");
            let name = raw.name().expect("utf8 name").into_owned();
            let header_start = raw.header_start();
            let data_start = raw.data_start().expect("data_start");
            let data_end = data_start + raw.compressed_size();
            data_starts.push(data_start);
            spans.push(EntrySpan {
                name,
                header_start,
                data_end,
            });
        }

        let vba0 = spans[0].clone();
        let vba0_data_start = data_starts[0];
        let styles = spans[1].clone();
        let styles_data_start = data_starts[1];
        let chart = spans[2].clone();
        let chart_data_start = data_starts[2];
        assert_eq!(vba0.header_start, 0);
        assert_eq!(
            styles.data_end, chart.header_start,
            "chartsheet header must sit contiguously at styles EOF"
        );

        let observer = Rc::new(RefCell::new(SemanticReadLog::default()));
        let mut reader = ObservedZipReader::new(&bytes, spans, dir_start, Rc::clone(&observer));

        // 0. EOCD tail scan masks bytes below `dir_start` to zeroes and records no disallowed read.
        let file_len = bytes.len() as u64;
        let tail_start = file_len.saturating_sub(1024);
        assert!(tail_start < dir_start);
        reader.seek(SeekFrom::Start(tail_start)).expect("seek tail");
        let mut tail = vec![0xFFu8; usize::try_from(file_len - tail_start).unwrap()];
        reader.read_exact(&mut tail).expect("eocd tail scan");
        let masked_len = usize::try_from(dir_start - tail_start).unwrap();
        assert!(tail[..masked_len].iter().all(|&b| b == 0));
        assert_eq!(
            &tail[masked_len..],
            &bytes[usize::try_from(dir_start).unwrap()..]
        );
        assert!(observer.borrow().entries_read.is_empty());
        assert!(observer.borrow().disallowed_reads.is_empty());

        // 1. Offset-0 8-byte CFBF magic probe succeeds without recording entry 0.
        reader.seek(SeekFrom::Start(0)).expect("seek 0 for magic");
        let mut magic = [0u8; 8];
        reader.read_exact(&mut magic).expect("magic probe");
        assert!(observer.borrow().entries_read.is_empty());
        assert!(observer.borrow().disallowed_reads.is_empty());

        // 2. Reading allowed `xl/styles.xml` to EOF leaves cursor at `chart.header_start`.
        //    `stream_position()` and restore seeks at `chart.header_start` must succeed with
        //    zero disallowed reads.
        reader
            .seek(SeekFrom::Start(styles_data_start))
            .expect("seek styles");
        let mut styles_buf =
            vec![0u8; usize::try_from(styles.data_end - styles_data_start).unwrap()];
        reader.read_exact(&mut styles_buf).expect("read styles");
        assert_eq!(
            reader
                .stream_position()
                .expect("stream_position at chart header"),
            chart.header_start
        );
        assert_eq!(
            reader
                .seek(SeekFrom::Start(chart.header_start))
                .expect("restore seek to chart header"),
            chart.header_start
        );
        assert!(observer.borrow().disallowed_reads.is_empty());
        assert!(
            !observer
                .borrow()
                .entries_read
                .iter()
                .any(|e| e == "xl/chartsheets/sheet1.xml")
        );

        // 3. Direct read of disallowed non-zero local header (`chart.header_start`) is refused
        //    with PermissionDenied, returns 0 bytes (buffer untouched), and records disallowed read.
        let mut sentinel = [0xAAu8; 30];
        let err = reader
            .read(&mut sentinel)
            .expect_err("disallowed non-zero header read must fail");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(sentinel, [0xAAu8; 30]);
        assert_eq!(
            reader.stream_position().expect("cursor unchanged"),
            chart.header_start
        );

        // 4. Direct read of disallowed non-zero payload (`chart_data_start` and mid-payload) fails.
        for pos in [chart_data_start, chart_data_start + 3] {
            reader.seek(SeekFrom::Start(pos)).expect("seek chart data");
            let mut buf = [0xBBu8; 4];
            let err = reader
                .read(&mut buf)
                .expect_err("disallowed non-zero payload read must fail");
            assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(buf, [0xBBu8; 4]);
            assert_eq!(reader.stream_position().expect("cursor unchanged"), pos);
        }

        // 5. Direct read of entry-0 disallowed local header (>8 bytes) and payload (`header_start == 0`)
        //    are refused with PermissionDenied and return 0 bytes.
        reader.seek(SeekFrom::Start(0)).expect("seek 0");
        let mut hdr0 = [0xCCu8; 30];
        let err = reader
            .read(&mut hdr0)
            .expect_err("entry-0 disallowed local header read >8 bytes must fail");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(hdr0, [0xCCu8; 30]);

        for pos in [vba0_data_start, vba0_data_start + 4] {
            reader.seek(SeekFrom::Start(pos)).expect("seek vba0 data");
            let mut buf = [0xDDu8; 4];
            let err = reader
                .read(&mut buf)
                .expect_err("entry-0 disallowed payload read must fail");
            assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(buf, [0xDDu8; 4]);
            assert_eq!(reader.stream_position().expect("cursor unchanged"), pos);
        }

        let log = observer.borrow();
        assert!(
            log.disallowed_reads
                .iter()
                .any(|e| e == "xl/chartsheets/sheet1.xml")
        );
        assert!(
            log.disallowed_reads
                .iter()
                .any(|e| e == "xl/vbaProject.bin")
        );
    }

    #[test]
    fn scan_never_panics_on_random_and_mutated_bytes() {
        let mut r = rng::Rng::new(1);
        for _ in 0..200 {
            let len = (r.next_u64() % 513) as usize;
            let bytes = r.bytes(len);
            let _ = scan(&bytes, "xlsx", &Limits::DEFAULT);
        }
        for _ in 0..200 {
            let len = (r.next_u64() % 257) as usize;
            let raw = r.bytes(len);
            let s = String::from_utf8_lossy(&raw);
            let _ = calc_mode(&s);
        }
    }
}
