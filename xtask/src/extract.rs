//! Text extraction from stored originals and locator generation.
//!
//! **Responsibility.** Extract text pages and extraction records (`extraction.toml`)
//! from stored source originals, or attach supplied UTF-8 text.
//!
//! **Rules.** Follow repo rules: pure fieldbook-core types, no unchecked indexing,
//! respect size limit `MAX_ORIGINAL_BYTES`, no unwrap/expect/panic in non-test code.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use fieldbook_core::extraction::csv_rows::CsvRows;
use fieldbook_core::extraction::methods::{
    CSV_ROWS, CSV_ROWS_ID, HTML_ENTITIES, HTML_STRIP, PDFTOTEXT_LAYOUT, PDFTOTEXT_LAYOUT_ID,
    PDFTOTEXT_READING, PDFTOTEXT_READING_ID, XLSX_SHEETS, XLSX_SHEETS_ID,
};
use fieldbook_core::extraction::xlsx_sheets::XlsxSheets;
use fieldbook_core::extraction::{
    ExtractError, Extraction, ExtractionToml, Extractor, HtmlEntities, HtmlStrip, LocatorPages,
    MAX_ORIGINAL_BYTES, PageText, SUPPLIED_TOOL, SUPPLIED_TOOL_VERSION, build_record,
    page_file_name, page_limit_refusal, select,
};
use fieldbook_core::ids::VersionId;

#[cfg(test)]
#[expect(
    clippy::duplicate_mod,
    reason = "shared extractor suite is included at file level per card spec"
)]
#[path = "../../tests/support/extractor_suite.rs"]
mod extractor_suite;
#[cfg(test)]
#[expect(
    clippy::duplicate_mod,
    reason = "shared seeded test RNG is included at file level per card spec"
)]
#[path = "../../tests/support/rng.rs"]
mod rng;

/// PDF text extractor using the external `pdftotext` tool with layout preservation.
#[derive(Debug, Clone)]
pub struct PdftotextLayout {
    program: String,
}

impl PdftotextLayout {
    /// Construct a new PDF layout extractor using the default `pdftotext` binary.
    pub fn new() -> Self {
        Self {
            program: "pdftotext".to_owned(),
        }
    }

    /// Construct a PDF layout extractor using a specified executable name.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "tests build the extractor with another program name"
        )
    )]
    pub fn with_program(name: &str) -> Self {
        Self {
            program: name.to_owned(),
        }
    }

    /// Probe the version of the `pdftotext` executable.
    pub fn tool_version(&self) -> Result<String, ExtractError> {
        let output = Command::new(&self.program)
            .arg("-v")
            .stdin(Stdio::null())
            .output();
        let out = match output {
            Ok(o) => o,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(ExtractError::ToolMissing(self.program.clone()));
            }
            Err(_) => return Err(ExtractError::ToolFailed { status: -1 }),
        };
        let err_text = String::from_utf8_lossy(&out.stderr);
        let out_text = String::from_utf8_lossy(&out.stdout);
        let version = crate::tools::Version::find_in(&err_text)
            .or_else(|| crate::tools::Version::find_in(&out_text));
        match version {
            Some(v) => Ok(v.to_string()),
            None => Err(ExtractError::ToolFailed { status: 0 }),
        }
    }
}

impl Default for PdftotextLayout {
    fn default() -> Self {
        Self::new()
    }
}

fn run_pdftotext(program: &str, args: &[&str], bytes: &[u8]) -> Result<Vec<u8>, ExtractError> {
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if len > MAX_ORIGINAL_BYTES {
        return Err(ExtractError::TooLarge { bytes: len });
    }

    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                ExtractError::ToolMissing(program.to_owned())
            } else {
                ExtractError::ToolFailed { status: -1 }
            }
        })?;

    let output = std::thread::scope(|s| {
        let stdin = child.stdin.take();
        s.spawn(move || {
            if let Some(mut pipe) = stdin {
                use std::io::Write;
                let _ = pipe.write_all(bytes);
            }
        });
        child.wait_with_output()
    });

    let out = output.map_err(|_| ExtractError::ToolFailed { status: -1 })?;
    match out.status.code() {
        Some(0) => Ok(out.stdout),
        Some(code) => Err(ExtractError::ToolFailed { status: code }),
        None => Err(ExtractError::ToolFailed { status: -1 }),
    }
}

impl Extractor for PdftotextLayout {
    fn id(&self) -> &'static str {
        PDFTOTEXT_LAYOUT_ID
    }

    fn accepts(&self, ext: &str, _head: &[u8]) -> bool {
        ext.eq_ignore_ascii_case("pdf")
    }

    fn extract(&self, bytes: &[u8], _ext: &str) -> Result<Extraction, ExtractError> {
        let stdout = run_pdftotext(
            &self.program,
            &crate::versions::pdftotext_layout_v1::ARGS,
            bytes,
        )?;
        let parts = crate::versions::pdftotext_layout_v1::pages_from_stdout(&stdout);
        if parts.is_empty() {
            return Err(ExtractError::ToolFailed { status: 0 });
        }

        let mut pages = Vec::with_capacity(parts.len());
        for (i, text) in parts.into_iter().enumerate() {
            let number = u32::try_from(i.saturating_add(1)).unwrap_or(u32::MAX);
            pages.push(PageText { number, text });
        }

        Ok(Extraction {
            method: PDFTOTEXT_LAYOUT,
            pages,
            table: None,
        })
    }
}

/// PDF text extractor using `pdftotext` in reading order with line-end hyphens preserved.
#[derive(Debug, Clone)]
pub struct PdftotextReading {
    program: String,
}

impl PdftotextReading {
    /// Construct a new PDF reading-order extractor using the default `pdftotext` binary.
    pub fn new() -> Self {
        Self {
            program: "pdftotext".to_owned(),
        }
    }

    /// Construct a PDF reading-order extractor using a specified executable name.
    pub fn with_program(name: &str) -> Self {
        Self {
            program: name.to_owned(),
        }
    }
}

impl Default for PdftotextReading {
    fn default() -> Self {
        Self::new()
    }
}

impl Extractor for PdftotextReading {
    fn id(&self) -> &'static str {
        PDFTOTEXT_READING_ID
    }

    fn accepts(&self, ext: &str, _head: &[u8]) -> bool {
        ext.eq_ignore_ascii_case("pdf")
    }

    fn extract(&self, bytes: &[u8], _ext: &str) -> Result<Extraction, ExtractError> {
        let stdout = run_pdftotext(
            &self.program,
            &crate::versions::pdftotext_reading_v1::ARGS,
            bytes,
        )?;
        let parts = crate::versions::pdftotext_reading_v1::pages_from_stdout(&stdout);
        if parts.is_empty() {
            return Err(ExtractError::ToolFailed { status: 0 });
        }

        let mut pages = Vec::with_capacity(parts.len());
        for (i, text) in parts.into_iter().enumerate() {
            let number = u32::try_from(i.saturating_add(1)).unwrap_or(u32::MAX);
            pages.push(PageText { number, text });
        }

        Ok(Extraction {
            method: PDFTOTEXT_READING,
            pages,
            table: None,
        })
    }
}

/// Settings for extracting originals.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    /// PDF extractor instance.
    pub pdf: PdftotextLayout,
    /// Pinned poppler version, if available.
    pub pin: Option<String>,
}

/// The outcome of running an extraction command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Process exit status: 0 success, 1 failure, 3 tool missing.
    pub exit: u8,
    /// Standard output lines.
    pub out: Vec<String>,
    /// Standard error lines.
    pub err: Vec<String>,
}

struct OriginalFile {
    path: PathBuf,
    file_name: String,
    ext: String,
}

fn find_stored_original(root: &Path, id: &str) -> Result<OriginalFile, String> {
    let public_dir = root.join("corpus/sources/public");
    let Ok(read_dir) = std::fs::read_dir(&public_dir) else {
        return Err(format!(
            "{id}: no stored original under corpus/sources/public"
        ));
    };

    let mut entries: Vec<std::fs::DirEntry> = read_dir.flatten().collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if let Some((stem, ext)) = file_name.split_once('.')
            && stem == id
        {
            let ext = ext.to_owned();
            return Ok(OriginalFile {
                path: entry.path(),
                file_name,
                ext,
            });
        }
    }

    Err(format!(
        "{id}: no stored original under corpus/sources/public"
    ))
}

fn read_existing_record(toml_path: &Path, id: &str) -> Result<Option<ExtractionToml>, String> {
    if !toml_path.exists() {
        return Ok(None);
    }
    let bytes = std::fs::read(toml_path)
        .map_err(|err| format!("{id}: the existing extraction.toml cannot be read (1:1: {err})"))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| {
        format!("{id}: the existing extraction.toml cannot be read (1:1: not valid UTF-8 text)")
    })?;
    let record = ExtractionToml::parse(text)
        .map_err(|err| format!("{id}: the existing extraction.toml cannot be read ({err})"))?;
    Ok(Some(record))
}

fn read_kept_locators(
    toml_path: &Path,
    id: &str,
) -> Result<BTreeMap<String, LocatorPages>, String> {
    Ok(read_existing_record(toml_path, id)?
        .map(|record| record.locators)
        .unwrap_or_default())
}

fn write_file(path: &Path, content: &[u8]) -> Result<(), String> {
    std::fs::write(path, content).map_err(|err| err.to_string())
}

fn is_page_file(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('p').and_then(|s| s.strip_suffix(".txt")) else {
        return false;
    };
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
}

fn write_pages_and_record(
    text_dir: &Path,
    id: &str,
    extraction: &Extraction,
    record: &ExtractionToml,
) -> Result<(), String> {
    std::fs::create_dir_all(text_dir)
        .map_err(|err| format!("{id}: cannot write {}: {err}", text_dir.display()))?;

    let mut new_page_names = BTreeSet::new();
    for page in &extraction.pages {
        let fname = page_file_name(page.number);
        let page_path = text_dir.join(&fname);
        write_file(&page_path, page.text.as_bytes())
            .map_err(|err| format!("{id}: cannot write {}: {err}", page_path.display()))?;
        new_page_names.insert(fname);
    }

    if let Ok(entries) = std::fs::read_dir(text_dir) {
        for entry in entries.flatten() {
            let fname_os = entry.file_name();
            let fname = fname_os.to_string_lossy();
            if is_page_file(&fname) && !new_page_names.contains(fname.as_ref()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    let toml_path = text_dir.join("extraction.toml");
    let rendered = record.render();
    write_file(&toml_path, rendered.as_bytes())
        .map_err(|err| format!("{id}: cannot write {}: {err}", toml_path.display()))?;

    Ok(())
}

enum OneOutcome {
    Success,
    Failure,
    ToolMissing(String),
}

fn extract_one_with(
    root: &Path,
    id: &str,
    settings: &Settings,
    override_extractor: Option<&dyn Extractor>,
    requested_method: Option<&str>,
    out: &mut Vec<String>,
    err: &mut Vec<String>,
) -> OneOutcome {
    if VersionId::parse(id).is_err() {
        err.push(format!("{id}: not a version id"));
        return OneOutcome::Failure;
    }

    let orig = match find_stored_original(root, id) {
        Ok(f) => f,
        Err(e) => {
            err.push(e);
            return OneOutcome::Failure;
        }
    };

    let meta = match std::fs::metadata(&orig.path) {
        Ok(m) => m,
        Err(e) => {
            err.push(format!("{}: cannot read metadata: {e}", orig.file_name));
            return OneOutcome::Failure;
        }
    };
    let meta_len = meta.len();
    if meta_len > MAX_ORIGINAL_BYTES {
        err.push(format!(
            "{}: {}",
            orig.file_name,
            ExtractError::TooLarge { bytes: meta_len }
        ));
        return OneOutcome::Failure;
    }

    let bytes = match std::fs::read(&orig.path) {
        Ok(b) => b,
        Err(e) => {
            err.push(format!("{}: cannot read: {e}", orig.file_name));
            return OneOutcome::Failure;
        }
    };

    let lower_ext = orig.ext.to_ascii_lowercase();
    let head_len = 512.min(bytes.len());
    let head = bytes.get(..head_len).unwrap_or(&[]);

    let text_dir = root.join("corpus/sources/text").join(id);
    let toml_path = text_dir.join("extraction.toml");
    let existing = match read_existing_record(&toml_path, id) {
        Ok(rec) => rec,
        Err(e) => {
            err.push(e);
            return OneOutcome::Failure;
        }
    };
    let custom_csv = existing
        .as_ref()
        .filter(|rec| {
            override_extractor.is_none()
                && lower_ext == "csv"
                && rec.method.name() == CSV_ROWS
                && rec.window_rows.is_some_and(|w| w >= 1)
        })
        .and_then(|rec| rec.window_rows)
        .map(CsvRows::new);
    let custom_xlsx = existing
        .as_ref()
        .filter(|rec| {
            override_extractor.is_none()
                && matches!(lower_ext.as_str(), "xlsx" | "xlsm" | "xls" | "xlsb")
                && rec.method.name() == XLSX_SHEETS
                && rec.window_rows.is_some_and(|w| w >= 1)
        })
        .and_then(|rec| rec.window_rows)
        .map(XlsxSheets::new);

    let pdf_reading = PdftotextReading::with_program(&settings.pdf.program);
    let html_entities = HtmlEntities;
    let html_strip = HtmlStrip;

    let (extractor, is_pdf): (&dyn Extractor, bool) = if let Some(extor) = override_extractor {
        (extor, false)
    } else if let Some(method_name) = requested_method {
        match method_name {
            HTML_ENTITIES => {
                if !html_entities.accepts(&lower_ext, head) {
                    err.push(format!(
                        "{}: method `{method_name}` does not accept `.{lower_ext}`",
                        orig.file_name
                    ));
                    return OneOutcome::Failure;
                }
                (&html_entities, false)
            }
            HTML_STRIP => {
                if !html_strip.accepts(&lower_ext, head) {
                    err.push(format!(
                        "{}: method `{method_name}` does not accept `.{lower_ext}`",
                        orig.file_name
                    ));
                    return OneOutcome::Failure;
                }
                (&html_strip, false)
            }
            PDFTOTEXT_READING => {
                if !pdf_reading.accepts(&lower_ext, head) {
                    err.push(format!(
                        "{}: method `{method_name}` does not accept `.{lower_ext}`",
                        orig.file_name
                    ));
                    return OneOutcome::Failure;
                }
                (&pdf_reading, true)
            }
            PDFTOTEXT_LAYOUT => {
                if !settings.pdf.accepts(&lower_ext, head) {
                    err.push(format!(
                        "{}: method `{method_name}` does not accept `.{lower_ext}`",
                        orig.file_name
                    ));
                    return OneOutcome::Failure;
                }
                (&settings.pdf, true)
            }
            other => {
                err.push(format!("{id}: unsupported --method `{other}`"));
                return OneOutcome::Failure;
            }
        }
    } else if existing
        .as_ref()
        .is_some_and(|rec| rec.method.name() == HTML_ENTITIES)
        && html_entities.accepts(&lower_ext, head)
    {
        (&html_entities, false)
    } else if existing
        .as_ref()
        .is_some_and(|rec| rec.method.name() == PDFTOTEXT_READING)
        && pdf_reading.accepts(&lower_ext, head)
    {
        (&pdf_reading, true)
    } else if let Some(ref csv) = custom_csv {
        (csv, false)
    } else if let Some(ref xlsx) = custom_xlsx {
        (xlsx, false)
    } else if let Some(extor) = select(&lower_ext, head) {
        (extor, false)
    } else if lower_ext == "pdf" {
        (&settings.pdf, true)
    } else {
        err.push(format!(
            "{}: no extractor for this type; attach text with --source VERSION --text FILE",
            orig.file_name
        ));
        return OneOutcome::Failure;
    };

    let extraction = match extractor.extract(&bytes, &lower_ext) {
        Ok(e) => e,
        Err(ExtractError::ToolMissing(name)) => return OneOutcome::ToolMissing(name),
        Err(ExtractError::NotText) if extractor.id() == CSV_ROWS_ID => {
            err.push(format!("{}: not text; save as CSV UTF-8", extractor.id()));
            return OneOutcome::Failure;
        }
        Err(e) if extractor.id() == XLSX_SHEETS_ID => {
            err.push(format!("{}: {e}", extractor.id()));
            return OneOutcome::Failure;
        }
        Err(e) => {
            err.push(format!("{}: {}: {e}", extractor.id(), orig.file_name));
            return OneOutcome::Failure;
        }
    };

    if let Some(refusal) = page_limit_refusal(id, extraction.pages.len()) {
        err.push(refusal);
        return OneOutcome::Failure;
    }

    let (tool, tool_version) = if is_pdf {
        let ver = match settings.pdf.tool_version() {
            Ok(v) => v,
            Err(ExtractError::ToolMissing(name)) => return OneOutcome::ToolMissing(name),
            Err(e) => {
                err.push(format!("{}: {e}", orig.file_name));
                return OneOutcome::Failure;
            }
        };
        if let Some(pin) = &settings.pin
            && let crate::tools::PinCheck::Differs(msg) = crate::tools::poppler_pin_check(pin, &ver)
        {
            err.push(format!("warning: {msg}"));
        }
        ("pdftotext".to_owned(), ver)
    } else {
        let (name, ver) = extractor
            .id()
            .split_once('@')
            .unwrap_or((extractor.id(), "1"));
        (name.to_owned(), ver.to_owned())
    };

    let original_sha256 = fieldbook_core::hash::sha256_hex(&bytes);
    let kept = existing.map(|rec| rec.locators).unwrap_or_default();

    let record = build_record(&extraction, &tool, &tool_version, &original_sha256, &kept);

    if let Err(e) = write_pages_and_record(&text_dir, id, &extraction, &record) {
        err.push(e);
        return OneOutcome::Failure;
    }

    let n = extraction.pages.len();
    let t = record.thin_pages.len();
    let page_word = if n == 1 { "page" } else { "pages" };
    out.push(format!("{id}: {n} {page_word}, {t} with little or no text"));
    if !record.thin_pages.is_empty() {
        let thin_list = record
            .thin_pages
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        out.push(format!("{id}: thin pages {thin_list}; read the original"));
    }

    OneOutcome::Success
}

fn run_inner(
    root: &Path,
    versions: &[&str],
    settings: &Settings,
    override_extractor: Option<&dyn Extractor>,
    requested_method: Option<&str>,
) -> Outcome {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut has_failure = false;

    for version in versions {
        match extract_one_with(
            root,
            version,
            settings,
            override_extractor,
            requested_method,
            &mut out,
            &mut err,
        ) {
            OneOutcome::Success => {}
            OneOutcome::Failure => {
                has_failure = true;
            }
            OneOutcome::ToolMissing(name) => {
                err.push(format!("error: {name} is not installed"));
                return Outcome { exit: 3, out, err };
            }
        }
    }

    let exit = if has_failure { 1 } else { 0 };
    Outcome { exit, out, err }
}

/// Extract text and record metadata for a list of source versions.
pub fn run(root: &Path, versions: &[&str], settings: &Settings) -> Outcome {
    run_inner(root, versions, settings, None, None)
}

/// Extract text and record metadata for a list of source versions using an explicit method name.
pub fn run_with_method(
    root: &Path,
    versions: &[&str],
    settings: &Settings,
    method: Option<&str>,
) -> Outcome {
    run_inner(root, versions, settings, None, method)
}

/// Attach supplied text to a stored original version.
pub fn run_supplied(root: &Path, version: &str, text_file: &Path) -> Outcome {
    let mut out = Vec::new();
    let mut err = Vec::new();

    if VersionId::parse(version).is_err() {
        err.push(format!("{version}: not a version id"));
        return Outcome { exit: 1, out, err };
    }

    let orig = match find_stored_original(root, version) {
        Ok(f) => f,
        Err(e) => {
            err.push(e);
            return Outcome { exit: 1, out, err };
        }
    };

    let orig_meta = match std::fs::metadata(&orig.path) {
        Ok(m) => m,
        Err(e) => {
            err.push(format!("{}: cannot read metadata: {e}", orig.file_name));
            return Outcome { exit: 1, out, err };
        }
    };
    let orig_len = orig_meta.len();
    if orig_len > MAX_ORIGINAL_BYTES {
        err.push(format!(
            "{}: {}",
            orig.file_name,
            ExtractError::TooLarge { bytes: orig_len }
        ));
        return Outcome { exit: 1, out, err };
    }

    let orig_bytes = match std::fs::read(&orig.path) {
        Ok(b) => b,
        Err(e) => {
            err.push(format!("{}: cannot read: {e}", orig.file_name));
            return Outcome { exit: 1, out, err };
        }
    };
    let original_sha256 = fieldbook_core::hash::sha256_hex(&orig_bytes);

    let text_bytes = match std::fs::read(text_file) {
        Ok(b) => b,
        Err(e) => {
            err.push(format!("{}: cannot read: {e}", text_file.display()));
            return Outcome { exit: 1, out, err };
        }
    };

    let text_file_name = text_file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_else(|| text_file.to_str().unwrap_or(""));

    let extraction = match fieldbook_core::extraction::supplied_text(&text_bytes) {
        Ok(ext) => ext,
        Err(e) => {
            err.push(format!("{text_file_name}: {e}"));
            return Outcome { exit: 1, out, err };
        }
    };

    if let Some(refusal) = page_limit_refusal(version, extraction.pages.len()) {
        err.push(refusal);
        return Outcome { exit: 1, out, err };
    }

    for page in &extraction.pages {
        let findings = fieldbook_core::scan::marking::scan(&page.text);
        if let Some(first) = findings.first() {
            err.push(format!(
                "{version}: the supplied text holds a marking banner (`{}`); nothing written",
                first.matched
            ));
            return Outcome { exit: 1, out, err };
        }
        if fieldbook_core::scan::handling::has_non_public_inline(&page.text) {
            err.push(format!(
                "{version}: the supplied text holds a non-public handling line; nothing written"
            ));
            return Outcome { exit: 1, out, err };
        }
    }

    let text_dir = root.join("corpus/sources/text").join(version);
    let toml_path = text_dir.join("extraction.toml");
    let kept = match read_kept_locators(&toml_path, version) {
        Ok(k) => k,
        Err(e) => {
            err.push(e);
            return Outcome { exit: 1, out, err };
        }
    };

    let record = build_record(
        &extraction,
        SUPPLIED_TOOL,
        SUPPLIED_TOOL_VERSION,
        &original_sha256,
        &kept,
    );

    if let Err(e) = write_pages_and_record(&text_dir, version, &extraction, &record) {
        err.push(e);
        return Outcome { exit: 1, out, err };
    }

    let n = extraction.pages.len();
    let t = record.thin_pages.len();
    let page_word = if n == 1 { "page" } else { "pages" };
    out.push(format!(
        "{version}: {n} supplied {page_word}, {t} with little or no text; the text is not checked against the original"
    ));

    Outcome { exit: 0, out, err }
}

fn handle_outcome(outcome: &Outcome) -> Result<bool, String> {
    for line in &outcome.out {
        println!("{line}");
    }
    match outcome.exit {
        0 => {
            for line in &outcome.err {
                eprintln!("{line}");
            }
            Ok(true)
        }
        1 => {
            for line in &outcome.err {
                eprintln!("{line}");
            }
            Ok(false)
        }
        3 => {
            let last_idx = outcome.err.len().saturating_sub(1);
            for line in outcome.err.iter().take(last_idx) {
                eprintln!("{line}");
            }
            let last_err = outcome
                .err
                .last()
                .map(String::as_str)
                .unwrap_or("extraction failed");
            let msg = last_err.strip_prefix("error: ").unwrap_or(last_err);
            Err(msg.to_owned())
        }
        other => Err(format!("unexpected exit code {other}")),
    }
}

/// The `cargo xtask extract [--method METHOD] VERSION...` entry point.
pub fn command(root: &Path, versions: &[&str], method: Option<&str>) -> Result<bool, String> {
    let settings = Settings {
        pdf: PdftotextLayout::new(),
        pin: crate::tools::poppler_pin(root).ok(),
    };
    let outcome = match method {
        None => run(root, versions, &settings),
        Some(m) => run_with_method(root, versions, &settings, Some(m)),
    };
    handle_outcome(&outcome)
}

/// The `cargo xtask extract --source VERSION --text FILE` entry point.
pub fn command_supplied(root: &Path, version: &str, text_file: &Path) -> Result<bool, String> {
    let outcome = run_supplied(root, version, text_file);
    handle_outcome(&outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fieldbook_core::extraction::methods::{HTML_STRIP, PDFTOTEXT_LAYOUT, PLAIN};
    use fieldbook_core::extraction::{
        ExtractError, LocatorPages, MAX_ORIGINAL_BYTES, WeakEvidence,
    };
    use std::path::{Path, PathBuf};

    fn corpus_with(vid: &str, ext: &str, bytes: &[u8]) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().expect("tempdir");
        let public_dir = tmp.path().join("corpus/sources/public");
        std::fs::create_dir_all(&public_dir).expect("create_dir_all");
        let file_path = public_dir.join(format!("{vid}.{ext}"));
        std::fs::write(&file_path, bytes).expect("write original");
        tmp
    }

    fn settings() -> Settings {
        Settings {
            pdf: PdftotextLayout::new(),
            pin: None,
        }
    }

    fn text_dir(root: &Path, vid: &str) -> PathBuf {
        root.join("corpus/sources/text").join(vid)
    }

    fn read_record(root: &Path, vid: &str) -> ExtractionToml {
        let path = text_dir(root, vid).join("extraction.toml");
        let text = std::fs::read_to_string(&path).expect("read extraction.toml");
        ExtractionToml::parse(&text).expect("parse extraction.toml")
    }

    #[cfg(unix)]
    fn stand_in_program(dir: &Path, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("stand-in-pdftotext");
        std::fs::write(&path, script).expect("write stand-in");
        let mut perms = std::fs::metadata(&path)
            .expect("stat stand-in")
            .permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).expect("make stand-in executable");
        path
    }

    fn long_text() -> Vec<u8> {
        b"Synthetic section text for the extraction tests, long enough that no page is thin.\n\
Synthetic section text for the extraction tests, long enough that no page is thin.\n"
            .to_vec()
    }

    #[test]
    fn plain_text_is_copied() {
        let orig_bytes = long_text();
        let tmp = corpus_with("S-0001-v1", "txt", &orig_bytes);
        let orig_path = tmp.path().join("corpus/sources/public/S-0001-v1.txt");

        let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome.exit, 0);

        let p0001_path = text_dir(tmp.path(), "S-0001-v1").join("p0001.txt");
        let p0001_bytes = std::fs::read(&p0001_path).expect("read p0001.txt");
        assert_eq!(p0001_bytes, orig_bytes);

        let toml_path = text_dir(tmp.path(), "S-0001-v1").join("extraction.toml");
        let raw_toml = std::fs::read_to_string(&toml_path).expect("read extraction.toml");
        assert!(raw_toml.lines().any(|l| l == "thin_pages = []"));

        let record = read_record(tmp.path(), "S-0001-v1");
        assert_eq!(record.method.name(), "plain");
        assert_eq!(record.tool, "plain");
        assert_eq!(record.tool_version, "1");
        assert_eq!(record.page_count, 1);
        assert!(record.thin_pages.is_empty());
        assert_eq!(
            record.original_sha256,
            fieldbook_core::hash::sha256_hex(&orig_bytes)
        );
        assert_eq!(
            record.pages.get("p0001").map(String::as_str),
            Some(fieldbook_core::hash::sha256_hex(&p0001_bytes).as_str())
        );

        let current_orig = std::fs::read(&orig_path).expect("read original");
        assert_eq!(current_orig, orig_bytes);
    }

    #[test]
    fn html_is_stripped() {
        let sample_html = include_bytes!("../../tests/fixtures/extract/html-strip/sample.html");
        let expected_txt =
            include_str!("../../tests/fixtures/extract/html-strip/sample.expected.txt");

        let tmp = corpus_with("S-0001-v1", "html", sample_html);
        let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome.exit, 0);

        let p0001_path = text_dir(tmp.path(), "S-0001-v1").join("p0001.txt");
        let p0001_str = std::fs::read_to_string(&p0001_path).expect("read p0001.txt");
        assert_eq!(p0001_str, expected_txt);

        let record = read_record(tmp.path(), "S-0001-v1");
        assert_eq!(record.method.name(), "html-strip");
    }

    #[test]
    fn rerun_keeps_hand_locators() {
        let orig_text = format!(
            "Section 3 Synthetic scope\n{}",
            String::from_utf8(long_text()).expect("utf8")
        );
        let tmp = corpus_with("S-0001-v1", "txt", orig_text.as_bytes());

        let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome.exit, 0);

        let record = read_record(tmp.path(), "S-0001-v1");
        assert_eq!(
            record.locators.get("3"),
            Some(&LocatorPages { first: 1, last: 1 })
        );

        let mut mod_record = record.clone();
        mod_record
            .locators
            .insert("Hand (a)".to_owned(), LocatorPages { first: 1, last: 1 });
        mod_record
            .locators
            .insert("3".to_owned(), LocatorPages { first: 1, last: 2 });
        let toml_path = text_dir(tmp.path(), "S-0001-v1").join("extraction.toml");
        std::fs::write(&toml_path, mod_record.render()).expect("write rendered toml");

        let outcome2 = run(tmp.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome2.exit, 0);

        let second_record = read_record(tmp.path(), "S-0001-v1");
        assert_eq!(
            second_record.locators.get("Hand (a)"),
            Some(&LocatorPages { first: 1, last: 1 })
        );
        assert_eq!(
            second_record.locators.get("3"),
            Some(&LocatorPages { first: 1, last: 2 })
        );

        let p0001_path = text_dir(tmp.path(), "S-0001-v1").join("p0001.txt");
        let p0001_str = std::fs::read_to_string(&p0001_path).expect("read p0001.txt");
        assert_eq!(p0001_str, orig_text);
    }

    #[test]
    fn same_input_same_output() {
        let bytes = long_text();
        let tmp1 = corpus_with("S-0001-v1", "txt", &bytes);
        let tmp2 = corpus_with("S-0001-v1", "txt", &bytes);

        let outcome1 = run(tmp1.path(), &["S-0001-v1"], &settings());
        let outcome2 = run(tmp2.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome1.exit, 0);
        assert_eq!(outcome2.exit, 0);

        let p0001_1 = std::fs::read(text_dir(tmp1.path(), "S-0001-v1").join("p0001.txt"))
            .expect("read p0001");
        let p0001_2 = std::fs::read(text_dir(tmp2.path(), "S-0001-v1").join("p0001.txt"))
            .expect("read p0001");
        assert_eq!(p0001_1, p0001_2);

        let toml1 = std::fs::read(text_dir(tmp1.path(), "S-0001-v1").join("extraction.toml"))
            .expect("read toml");
        let toml2 = std::fs::read(text_dir(tmp2.path(), "S-0001-v1").join("extraction.toml"))
            .expect("read toml");
        assert_eq!(toml1, toml2);

        let outcome3 = run(tmp1.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome3.exit, 0);

        let p0001_3 = std::fs::read(text_dir(tmp1.path(), "S-0001-v1").join("p0001.txt"))
            .expect("read p0001");
        let toml3 = std::fs::read(text_dir(tmp1.path(), "S-0001-v1").join("extraction.toml"))
            .expect("read toml");
        assert_eq!(p0001_1, p0001_3);
        assert_eq!(toml1, toml3);
    }

    #[test]
    fn not_text_is_refused() {
        let tmp = corpus_with("S-0001-v1", "txt", &[0xff, 0xfe, b'a', 0x80]);
        let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome.exit, 1);
        assert!(!text_dir(tmp.path(), "S-0001-v1").exists());
        assert!(
            outcome
                .err
                .iter()
                .any(|line| line.contains("S-0001-v1.txt") && line.contains("UTF-8"))
        );
    }

    #[test]
    fn too_large_is_refused() {
        assert_eq!(MAX_ORIGINAL_BYTES, 33_554_432);

        {
            let bytes = vec![b'a'; 33_554_432];
            let tmp = corpus_with("S-0001-v1", "txt", &bytes);
            drop(bytes);
            let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
            assert_eq!(outcome.exit, 0);
            assert!(text_dir(tmp.path(), "S-0001-v1").exists());
        }

        {
            let bytes = vec![b'a'; 33_554_433];
            let tmp = corpus_with("S-0001-v1", "txt", &bytes);
            drop(bytes);
            let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
            assert_eq!(outcome.exit, 1);
            assert!(!text_dir(tmp.path(), "S-0001-v1").exists());
            assert!(outcome.err.iter().any(|line| line.contains("33554433")));
        }

        {
            let bytes = vec![b'a'; 33_554_433];
            let tmp = corpus_with("S-0001-v1", "pdf", &bytes);
            drop(bytes);
            let s = Settings {
                pdf: PdftotextLayout::with_program("fieldbook-no-such-program"),
                pin: None,
            };
            let outcome = run(tmp.path(), &["S-0001-v1"], &s);
            assert_eq!(outcome.exit, 1);
            assert!(!text_dir(tmp.path(), "S-0001-v1").exists());
            assert!(outcome.err.iter().any(|line| line.contains("33554433")));
        }
    }

    #[test]
    fn a_missing_tool_is_exit_3() {
        let extractor = PdftotextLayout::with_program("fieldbook-no-such-program");
        assert_eq!(
            extractor.extract(b"%PDF-1.4", "pdf"),
            Err(ExtractError::ToolMissing(
                "fieldbook-no-such-program".to_owned()
            ))
        );

        let tmp = corpus_with("S-0001-v1", "pdf", b"%PDF-1.4");
        let s = Settings {
            pdf: extractor,
            pin: None,
        };
        let outcome = run(tmp.path(), &["S-0001-v1"], &s);
        assert_eq!(outcome.exit, 3);
        assert!(
            outcome
                .err
                .iter()
                .any(|line| line.contains("fieldbook-no-such-program"))
        );
        assert!(!text_dir(tmp.path(), "S-0001-v1").exists());
    }

    #[test]
    #[cfg(unix)]
    fn a_failing_tool_names_the_status() {
        let extractor = PdftotextLayout::with_program("false");
        assert_eq!(
            extractor.extract(b"%PDF-1.4", "pdf"),
            Err(ExtractError::ToolFailed { status: 1 })
        );

        let tmp = corpus_with("S-0001-v1", "pdf", b"%PDF-1.4");
        let s = Settings {
            pdf: extractor,
            pin: None,
        };
        let outcome = run(tmp.path(), &["S-0001-v1"], &s);
        assert_eq!(outcome.exit, 1);
        assert!(!text_dir(tmp.path(), "S-0001-v1").exists());
        assert!(
            outcome
                .err
                .iter()
                .any(|line| line.contains("S-0001-v1.pdf") && line.contains("status 1"))
        );
    }

    #[test]
    fn html_with_no_text_is_thin() {
        let tmp = corpus_with("S-0001-v1", "html", b"<html><body></body></html>");
        let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome.exit, 0);

        let record = read_record(tmp.path(), "S-0001-v1");
        assert_eq!(record.page_count, 1);
        assert_eq!(record.thin_pages, vec![1]);
        assert!(outcome.out.iter().any(|line| line.contains("thin pages")));
    }

    #[test]
    fn exit_is_one_after_a_refusal_and_the_rest_are_still_written() {
        let tmp = corpus_with("S-0001-v1", "txt", &[0xff, 0xfe, b'a', 0x80]);
        let public_dir = tmp.path().join("corpus/sources/public");
        std::fs::write(public_dir.join("S-0002-v1.txt"), long_text()).expect("write S-0002-v1");

        let outcome = run(tmp.path(), &["S-0001-v1", "S-0002-v1"], &settings());
        assert_eq!(outcome.exit, 1);

        assert!(!text_dir(tmp.path(), "S-0001-v1").exists());
        assert!(text_dir(tmp.path(), "S-0002-v1").exists());
        assert!(text_dir(tmp.path(), "S-0002-v1").join("p0001.txt").exists());
    }

    #[test]
    fn a_type_with_no_extractor_names_the_fallback() {
        let tmp = corpus_with("S-0001-v1", "ods", b"synthetic ods content");
        let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome.exit, 1);
        assert!(outcome.err.iter().any(|line| line.contains("--source")));
    }

    #[test]
    fn a_missing_original_is_exit_1() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome.exit, 1);
        assert!(
            outcome
                .err
                .iter()
                .any(|line| line.contains("no stored original"))
        );
    }

    #[test]
    fn a_bad_version_id_is_exit_1() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let outcome = run(tmp.path(), &["not-a-valid-version-id"], &settings());
        assert_eq!(outcome.exit, 1);
        assert!(
            outcome
                .err
                .iter()
                .any(|line| line.contains("not a version id"))
        );
    }

    #[test]
    fn stale_pages_are_removed() {
        let tmp = corpus_with("S-0001-v1", "txt", &long_text());
        let tdir = text_dir(tmp.path(), "S-0001-v1");
        std::fs::create_dir_all(&tdir).expect("create_dir_all");
        let p0009 = tdir.join("p0009.txt");
        let notes = tdir.join("notes.md");
        std::fs::write(&p0009, b"stale page").expect("write p0009");
        std::fs::write(&notes, b"# Notes").expect("write notes.md");

        let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome.exit, 0);

        assert!(!p0009.exists(), "p0009.txt must be removed");
        assert!(notes.exists(), "notes.md must remain");
        assert!(tdir.join("p0001.txt").exists(), "p0001.txt must be written");
    }

    #[test]
    fn supplied_text_is_attached_to_any_original_type() {
        let exts = [
            "xls", "xml", "json", "yaml", "pdf", "eml", "msg", "doc", "docx", "txt", "md",
        ];
        for ext in exts {
            let orig_bytes = format!("synthetic {ext} original bytes\n").into_bytes();
            let tmp = corpus_with("S-0001-v1", ext, &orig_bytes);
            let orig_path = tmp
                .path()
                .join(format!("corpus/sources/public/S-0001-v1.{ext}"));

            let mut supplied_content = long_text();
            supplied_content.extend_from_slice(b"[page break]\nshort\n");
            let supplied_path = tmp.path().join("supplied.txt");
            std::fs::write(&supplied_path, &supplied_content).expect("write supplied.txt");

            let outcome = run_supplied(tmp.path(), "S-0001-v1", &supplied_path);
            assert_eq!(outcome.exit, 0);

            let record = read_record(tmp.path(), "S-0001-v1");
            assert_eq!(record.method.name(), "supplied");
            assert_eq!(record.tool, "supplied");
            assert_eq!(record.tool_version, "1");
            assert_eq!(record.page_count, 2);
            assert_eq!(record.thin_pages, vec![2]);
            assert_eq!(
                record.original_sha256,
                fieldbook_core::hash::sha256_hex(&orig_bytes)
            );

            let current_orig = std::fs::read(&orig_path).expect("read original");
            assert_eq!(current_orig, orig_bytes);

            let location = format!("S-0001-v1.{ext}");
            assert_eq!(
                fieldbook_core::extraction::weak_evidence(&location, Some(&record)),
                Some(WeakEvidence::Supplied)
            );

            let mut modified_bytes = orig_bytes.clone();
            if let Some(first_byte) = modified_bytes.first_mut() {
                *first_byte ^= 0x01;
            }
            std::fs::write(&orig_path, &modified_bytes).expect("write modified original");
            let new_hash = fieldbook_core::hash::sha256_hex(&modified_bytes);
            assert_ne!(new_hash, record.original_sha256);
            let second_record = read_record(tmp.path(), "S-0001-v1");
            assert_eq!(second_record, record);
        }
    }

    #[test]
    fn supplied_text_with_a_marking_banner_is_refused() {
        let tmp = corpus_with("S-0001-v1", "txt", &long_text());
        let text_path = tmp.path().join("supplied.txt");
        std::fs::write(
            &text_path,
            b"NOFORN synthetic marking\nSynthetic body text\n",
        )
        .expect("write text");

        let outcome = run_supplied(tmp.path(), "S-0001-v1", &text_path);
        assert_eq!(outcome.exit, 1);
        assert!(!text_dir(tmp.path(), "S-0001-v1").exists());
    }

    #[test]
    fn supplied_text_with_a_non_public_handling_line_is_refused() {
        let tmp = corpus_with("S-0001-v1", "txt", &long_text());
        let text_path = tmp.path().join("supplied.txt");

        std::fs::write(
            &text_path,
            b"handling = [\"np-0007\"]\nSynthetic body text\n",
        )
        .expect("write text");
        let refused = run_supplied(tmp.path(), "S-0001-v1", &text_path);
        assert_eq!(refused.exit, 1);
        assert_eq!(refused.err.len(), 1);
        assert!(refused.err[0].contains("non-public handling"));
        assert!(!text_dir(tmp.path(), "S-0001-v1").exists());

        std::fs::write(
            &text_path,
            b"handling = [\"public\"]\nSynthetic body text, long enough that the page is not thin.\n",
        )
        .expect("write public text");
        let accepted = run_supplied(tmp.path(), "S-0001-v1", &text_path);
        assert_eq!(accepted.exit, 0);
        assert!(text_dir(tmp.path(), "S-0001-v1").join("p0001.txt").exists());
    }

    #[test]
    fn supplied_text_that_is_not_utf8_is_refused() {
        let tmp = corpus_with("S-0001-v1", "txt", &long_text());
        let text_path = tmp.path().join("supplied.txt");
        std::fs::write(&text_path, [0xff, 0xfe, b'a', 0x80]).expect("write text");

        let outcome = run_supplied(tmp.path(), "S-0001-v1", &text_path);
        assert_eq!(outcome.exit, 1);
        assert!(!text_dir(tmp.path(), "S-0001-v1").exists());
    }

    #[test]
    fn supplied_text_needs_a_stored_original() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let text_path = tmp.path().join("supplied.txt");
        std::fs::write(&text_path, long_text()).expect("write text");

        let outcome = run_supplied(tmp.path(), "S-0001-v1", &text_path);
        assert_eq!(outcome.exit, 1);
    }

    #[test]
    fn supplied_crlf_and_bom_are_normalised() {
        let tmp = corpus_with("S-0001-v1", "txt", &long_text());
        let text_path = tmp.path().join("supplied.txt");
        let mut text_bytes = vec![0xEF, 0xBB, 0xBF];
        text_bytes
            .extend_from_slice(b"Synthetic line 1 with CRLF\r\nSynthetic line 2 with CRLF\r\n");
        std::fs::write(&text_path, &text_bytes).expect("write text");

        let outcome = run_supplied(tmp.path(), "S-0001-v1", &text_path);
        assert_eq!(outcome.exit, 0);

        let p0001_path = text_dir(tmp.path(), "S-0001-v1").join("p0001.txt");
        let p0001_bytes = std::fs::read(&p0001_path).expect("read p0001.txt");
        assert!(!p0001_bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(!p0001_bytes.contains(&b'\r'));
        assert_eq!(
            p0001_bytes,
            b"Synthetic line 1 with CRLF\nSynthetic line 2 with CRLF\n"
        );
    }

    #[test]
    fn supplied_text_over_9999_pages_is_refused() {
        let tmp = corpus_with("S-0001-v1", "txt", &long_text());
        let text_path = tmp.path().join("supplied.txt");
        let content = "[page break]\n".repeat(9_999);
        let ext =
            fieldbook_core::extraction::supplied_text(content.as_bytes()).expect("supplied_text");
        assert_eq!(ext.pages.len(), 10_000);
        std::fs::write(&text_path, content.as_bytes()).expect("write supplied text");

        let outcome = run_supplied(tmp.path(), "S-0001-v1", &text_path);
        assert_eq!(outcome.exit, 1);
        assert_eq!(outcome.err.len(), 1);
        assert!(outcome.err[0].contains("S-0001-v1"));
        assert!(outcome.err[0].contains("10000"));
        assert!(!text_dir(tmp.path(), "S-0001-v1").exists());
    }

    #[test]
    fn supplied_text_boundary_9999_pages_is_accepted() {
        let tmp = corpus_with("S-0001-v1", "txt", &long_text());
        let text_path = tmp.path().join("supplied.txt");
        let content = "[page break]\n".repeat(9_998);
        std::fs::write(&text_path, content.as_bytes()).expect("write supplied text");

        let outcome = run_supplied(tmp.path(), "S-0001-v1", &text_path);
        assert_eq!(outcome.exit, 0);

        let tdir = text_dir(tmp.path(), "S-0001-v1");
        assert!(tdir.join("p9999.txt").exists());
        assert!(!tdir.join("p10000.txt").exists());
    }

    #[test]
    fn existing_text_dir_is_unchanged_after_refused_supplied_run() {
        let tmp = corpus_with("S-0001-v1", "txt", &long_text());
        let tdir = text_dir(tmp.path(), "S-0001-v1");
        std::fs::create_dir_all(&tdir).expect("create_dir_all");
        let p0001_path = tdir.join("p0001.txt");
        let marker_path = tdir.join("marker.txt");
        let p0001_initial = b"existing p0001 content\n";
        let marker_initial = b"existing marker content\n";
        std::fs::write(&p0001_path, p0001_initial).expect("write p0001");
        std::fs::write(&marker_path, marker_initial).expect("write marker");

        let text_path = tmp.path().join("supplied.txt");
        let content = "[page break]\n".repeat(9_999);
        std::fs::write(&text_path, content.as_bytes()).expect("write supplied text");

        let outcome = run_supplied(tmp.path(), "S-0001-v1", &text_path);
        assert_eq!(outcome.exit, 1);
        assert_eq!(outcome.err.len(), 1);
        assert!(outcome.err[0].contains("S-0001-v1"));
        assert!(outcome.err[0].contains("10000"));

        assert_eq!(
            std::fs::read(&p0001_path).expect("read p0001"),
            p0001_initial
        );
        assert_eq!(
            std::fs::read(&marker_path).expect("read marker"),
            marker_initial
        );
        assert!(!tdir.join("p10000.txt").exists());
        assert!(!tdir.join("extraction.toml").exists());
    }

    #[test]
    #[cfg(unix)]
    fn a_stand_in_pdftotext_reports_a_differing_version() {
        let tmp = corpus_with("S-0001-v1", "pdf", b"%PDF-1.4 synthetic\n");
        let script = "#!/bin/sh\n\
            if [ \"$1\" = \"-v\" ]; then\n\
              printf 'pdftotext version 9.9.9\\n' >&2\n\
              exit 0\n\
            fi\n\
            printf 'Synthetic page one text, long enough that no page is thin.\\f'\n\
            printf 'Synthetic page two text, long enough that no page is thin.\\f'\n";
        let program = stand_in_program(tmp.path(), script);

        let config_dir = tmp.path().join(".config");
        std::fs::create_dir_all(&config_dir).expect("create .config");
        std::fs::write(
            config_dir.join("tools.toml"),
            b"[poppler]\nversion = \"0.0.1\"\n",
        )
        .expect("write tools.toml");

        let s = Settings {
            pdf: PdftotextLayout::with_program(program.to_str().expect("utf-8 path")),
            pin: crate::tools::poppler_pin(tmp.path()).ok(),
        };
        let outcome = run(tmp.path(), &["S-0001-v1"], &s);

        assert_eq!(outcome.exit, 0);
        let record = read_record(tmp.path(), "S-0001-v1");
        assert_eq!(record.tool, "pdftotext");
        assert_eq!(record.tool_version, "9.9.9");
        assert_eq!(record.page_count, 2);
        let warning = outcome
            .err
            .iter()
            .find(|line| line.starts_with("warning:"))
            .expect("warning line in err");
        assert!(warning.contains("9.9.9"));
        assert!(warning.contains("0.0.1"));
    }

    #[test]
    #[cfg(unix)]
    fn a_stand_in_pdftotext_over_the_page_cap_is_refused() {
        let tmp = corpus_with("S-0001-v1", "pdf", b"%PDF-1.4 synthetic\n");
        let script = "#!/bin/sh\n\
            if [ \"$1\" = \"-v\" ]; then\n\
              printf 'pdftotext version 9.9.9\\n' >&2\n\
              exit 0\n\
            fi\n\
            i=0\n\
            while [ \"$i\" -lt 10000 ]; do\n\
              printf 'x\\f'\n\
              i=$((i + 1))\n\
            done\n";
        let program = stand_in_program(tmp.path(), script);

        let s = Settings {
            pdf: PdftotextLayout::with_program(program.to_str().expect("utf-8 path")),
            pin: None,
        };
        let outcome = run(tmp.path(), &["S-0001-v1"], &s);

        assert_eq!(outcome.exit, 1);
        assert!(!text_dir(tmp.path(), "S-0001-v1").exists());
        assert!(outcome.err.iter().any(|line| line.contains("S-0001-v1")
            && line.contains("10000")
            && line.contains("9999-page limit")));
        assert!(!outcome.err.iter().any(|line| line.starts_with("warning:")));
    }

    #[test]
    #[ignore = "needs pdftotext"]
    fn pdf_gives_one_file_per_page() {
        let pdf_bytes = include_bytes!("../tests/fixtures/synthetic-two-pages.pdf");
        let tmp = corpus_with("S-0001-v1", "pdf", pdf_bytes);

        let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome.exit, 0);

        let tdir = text_dir(tmp.path(), "S-0001-v1");
        let mut entries: Vec<String> = std::fs::read_dir(&tdir)
            .expect("read_dir")
            .filter_map(|e| {
                e.ok()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
            })
            .collect();
        entries.sort();
        assert_eq!(entries, vec!["extraction.toml", "p0001.txt", "p0002.txt"]);

        let record = read_record(tmp.path(), "S-0001-v1");
        assert_eq!(record.tool, "pdftotext");
        assert_eq!(record.method.name(), "pdftotext-layout");
        assert_eq!(record.page_count, 2);
        assert!(record.thin_pages.is_empty());

        let output = std::process::Command::new("pdftotext")
            .arg("-v")
            .output()
            .expect("run pdftotext -v");
        let err_text = String::from_utf8_lossy(&output.stderr);
        let out_text = String::from_utf8_lossy(&output.stdout);
        let expected_version = crate::tools::Version::find_in(&err_text)
            .or_else(|| crate::tools::Version::find_in(&out_text))
            .expect("find version")
            .to_string();
        assert_eq!(record.tool_version, expected_version);
    }

    #[test]
    #[ignore = "needs pdftotext"]
    fn image_only_page_is_listed() {
        let pdf_bytes = include_bytes!("../tests/fixtures/synthetic-blank-page.pdf");
        let tmp = corpus_with("S-0001-v1", "pdf", pdf_bytes);

        let outcome = run(tmp.path(), &["S-0001-v1"], &settings());
        assert_eq!(outcome.exit, 0);

        let record = read_record(tmp.path(), "S-0001-v1");
        assert_eq!(record.page_count, 2);
        assert_eq!(record.thin_pages, vec![2]);

        let p0002_path = text_dir(tmp.path(), "S-0001-v1").join("p0002.txt");
        let p0002_text = std::fs::read_to_string(&p0002_path).expect("read p0002.txt");
        assert!(p0002_text.trim().is_empty());
    }

    #[test]
    #[ignore = "needs pdftotext"]
    fn pdf_extracts_when_the_version_differs() {
        let pdf_bytes = include_bytes!("../tests/fixtures/synthetic-two-pages.pdf");
        let tmp = corpus_with("S-0001-v1", "pdf", pdf_bytes);

        let config_dir = tmp.path().join(".config");
        std::fs::create_dir_all(&config_dir).expect("create .config");
        std::fs::write(
            config_dir.join("tools.toml"),
            b"[poppler]\nversion = \"0.0.0\"\n",
        )
        .expect("write tools.toml");

        let s = Settings {
            pdf: PdftotextLayout::new(),
            pin: crate::tools::poppler_pin(tmp.path()).ok(),
        };
        let outcome = run(tmp.path(), &["S-0001-v1"], &s);
        assert_eq!(outcome.exit, 0);

        let record = read_record(tmp.path(), "S-0001-v1");
        let installed_version = s.pdf.tool_version().expect("installed tool_version");
        assert_eq!(record.tool_version, installed_version);

        let warning_line = outcome
            .err
            .iter()
            .find(|line| line.starts_with("warning:"))
            .expect("warning line in err");
        assert!(warning_line.contains("0.0.0"));
        assert!(warning_line.contains(&installed_version));
    }

    #[test]
    fn extractor_contract_plain() {
        super::extractor_suite::extractor_contract(
            &fieldbook_core::extraction::Plain,
            "txt",
            &super::extractor_suite::text_vectors(),
            &|e| {
                if e.method == PLAIN {
                    Ok(())
                } else {
                    Err(format!("unexpected method {}", e.method))
                }
            },
        );
    }

    #[test]
    fn extractor_contract_html_strip() {
        super::extractor_suite::extractor_contract(
            &fieldbook_core::extraction::HtmlStrip,
            "html",
            &super::extractor_suite::text_vectors(),
            &|e| {
                if e.method == HTML_STRIP {
                    Ok(())
                } else {
                    Err(format!("unexpected method {}", e.method))
                }
            },
        );
    }

    #[test]
    fn extractor_contract_missing_tool() {
        let extractor = PdftotextLayout::with_program("fieldbook-no-such-program");
        let vectors = [super::extractor_suite::Vector {
            name: "any input",
            input: b"%PDF-1.4".to_vec(),
            expect: super::extractor_suite::Expect::Refused("ToolMissing"),
        }];
        super::extractor_suite::extractor_contract(&extractor, "pdf", &vectors, &|_| {
            Err("validator should not be called".to_owned())
        });
    }

    #[test]
    #[cfg(unix)]
    fn extractor_contract_failing_tool() {
        let extractor = PdftotextLayout::with_program("false");
        let vectors = [super::extractor_suite::Vector {
            name: "any input",
            input: b"%PDF-1.4".to_vec(),
            expect: super::extractor_suite::Expect::Refused("ToolFailed"),
        }];
        super::extractor_suite::extractor_contract(&extractor, "pdf", &vectors, &|_| {
            Err("validator should not be called".to_owned())
        });
    }

    #[test]
    #[ignore = "needs pdftotext"]
    fn extractor_contract_pdftotext() {
        let extractor = PdftotextLayout::new();
        let vectors = [
            super::extractor_suite::Vector {
                name: "empty bytes",
                input: Vec::new(),
                expect: super::extractor_suite::Expect::Refused("ToolFailed"),
            },
            super::extractor_suite::Vector {
                name: "not a pdf",
                input: b"not a pdf".to_vec(),
                expect: super::extractor_suite::Expect::Refused("ToolFailed"),
            },
            super::extractor_suite::Vector {
                name: "synthetic blank page",
                input: include_bytes!("../tests/fixtures/synthetic-blank-page.pdf").to_vec(),
                expect: super::extractor_suite::Expect::Pages {
                    pages: 2,
                    thin: vec![2],
                },
            },
            super::extractor_suite::Vector {
                name: "synthetic two pages",
                input: include_bytes!("../tests/fixtures/synthetic-two-pages.pdf").to_vec(),
                expect: super::extractor_suite::Expect::Pages {
                    pages: 2,
                    thin: vec![],
                },
            },
        ];
        super::extractor_suite::extractor_contract(&extractor, "pdf", &vectors, &|e| {
            if e.method == PDFTOTEXT_LAYOUT {
                Ok(())
            } else {
                Err(format!("unexpected method {}", e.method))
            }
        });
    }

    #[test]
    #[ignore = "needs pdftotext"]
    fn contract_extractor_pdftotext_layout_1() {
        let input_bytes =
            include_bytes!("../../tests/fixtures/ports/extractor/pdftotext-layout@1/input.pdf");
        let expect_toml =
            include_str!("../../tests/fixtures/ports/extractor/pdftotext-layout@1/expect.toml");

        #[derive(serde::Deserialize)]
        struct ExpectFixture {
            method: String,
            pages: usize,
            thin_pages: Vec<u32>,
        }

        let expect: ExpectFixture = toml::from_str(expect_toml).expect("parse expect.toml");
        let extractor = PdftotextLayout::new();

        let vectors = [super::extractor_suite::Vector {
            name: "contract_extractor_pdftotext_layout_1",
            input: input_bytes.to_vec(),
            expect: super::extractor_suite::Expect::Pages {
                pages: expect.pages,
                thin: expect.thin_pages.clone(),
            },
        }];

        super::extractor_suite::extractor_contract(&extractor, "pdf", &vectors, &|e| {
            if e.method == expect.method {
                Ok(())
            } else {
                Err(format!("unexpected method {}", e.method))
            }
        });

        let extraction = extractor.extract(input_bytes, "pdf").expect("extract");
        assert_eq!(extraction.method, expect.method);
        assert_eq!(extraction.pages.len(), expect.pages);
        assert_eq!(
            fieldbook_core::extraction::thin_page_numbers(&extraction.pages),
            expect.thin_pages
        );
    }

    #[test]
    #[ignore = "needs pdftotext"]
    fn contract_extractor_pdftotext_reading_1() {
        let input_bytes =
            include_bytes!("../../tests/fixtures/ports/extractor/pdftotext-reading@1/input.pdf");
        let expect_toml =
            include_str!("../../tests/fixtures/ports/extractor/pdftotext-reading@1/expect.toml");

        #[derive(serde::Deserialize)]
        struct ExpectFixture {
            method: String,
            pages: usize,
            thin_pages: Vec<u32>,
        }

        let expect: ExpectFixture = toml::from_str(expect_toml).expect("parse expect.toml");
        let extractor = PdftotextReading::new();

        let vectors = [super::extractor_suite::Vector {
            name: "contract_extractor_pdftotext_reading_1",
            input: input_bytes.to_vec(),
            expect: super::extractor_suite::Expect::Pages {
                pages: expect.pages,
                thin: expect.thin_pages.clone(),
            },
        }];

        super::extractor_suite::extractor_contract(&extractor, "pdf", &vectors, &|e| {
            if e.method == expect.method {
                Ok(())
            } else {
                Err(format!("unexpected method {}", e.method))
            }
        });

        let extraction = extractor.extract(input_bytes, "pdf").expect("extract");
        assert_eq!(extraction.method, expect.method);
        assert_eq!(extraction.pages.len(), expect.pages);
        assert_eq!(
            fieldbook_core::extraction::thin_page_numbers(&extraction.pages),
            expect.thin_pages
        );
    }

    #[test]
    fn explicit_method_selects_html_entities_and_preserves_it_on_reextract() {
        let sample_html = include_bytes!("../../tests/fixtures/extract/html-entities/sample.html");
        let expected_txt =
            include_str!("../../tests/fixtures/extract/html-entities/sample.expected.txt");
        let dir = corpus_with("S-0001-v1", "html", sample_html);

        let outcome = run_with_method(
            dir.path(),
            &["S-0001-v1"],
            &settings(),
            Some("html-entities"),
        );
        assert_eq!(outcome.exit, 0, "err: {:?}", outcome.err);

        let text_dir = dir.path().join("corpus/sources/text/S-0001-v1");
        let record = ExtractionToml::parse(
            &std::fs::read_to_string(text_dir.join("extraction.toml")).expect("read toml"),
        )
        .expect("parse toml");
        assert_eq!(record.method.name(), "html-entities");
        assert_eq!(record.tool, "html-entities");
        assert_eq!(
            std::fs::read_to_string(text_dir.join("p0001.txt")).expect("read p0001"),
            expected_txt
        );
        assert!(record.locators.contains_key("42.302"));
        assert!(record.locators.contains_key("31.106"));

        // Re-running without --method preserves html-entities from the existing extraction.toml.
        let rerun = run(dir.path(), &["S-0001-v1"], &settings());
        assert_eq!(rerun.exit, 0, "err: {:?}", rerun.err);
        let record2 = ExtractionToml::parse(
            &std::fs::read_to_string(text_dir.join("extraction.toml")).expect("read toml"),
        )
        .expect("parse toml");
        assert_eq!(record2.method.name(), "html-entities");
    }

    #[test]
    #[cfg(unix)]
    fn explicit_method_selects_pdftotext_reading_and_refuses_mismatched_extension() {
        let dir = corpus_with("S-0001-v1", "pdf", b"%PDF-1.4\n");
        let standin = stand_in_program(
            dir.path(),
            "#!/bin/sh\n\
             if [ \"$1\" = \"-v\" ]; then\n\
               printf 'pdftotext version 26.10.0\\n' >&2\n\
               exit 0\n\
             fi\n\
             if [ \"$1\" = \"-remove-hyphens\" ] && [ \"$2\" = \"none\" ]; then\n\
               printf 'Reading order labor-\\nhour page with plenty of synthetic characters for check.\\f'\n\
               exit 0\n\
             fi\n\
             exit 2\n",
        );
        let s = Settings {
            pdf: PdftotextLayout::with_program(standin.to_str().expect("utf8")),
            pin: Some("26.10.0".to_owned()),
        };

        let outcome = run_with_method(dir.path(), &["S-0001-v1"], &s, Some("pdftotext-reading"));
        assert_eq!(outcome.exit, 0, "err: {:?}", outcome.err);

        let text_dir = dir.path().join("corpus/sources/text/S-0001-v1");
        let record = ExtractionToml::parse(
            &std::fs::read_to_string(text_dir.join("extraction.toml")).expect("read toml"),
        )
        .expect("parse toml");
        assert_eq!(record.method.name(), "pdftotext-reading");
        assert_eq!(record.tool, "pdftotext");

        // Re-running without --method preserves pdftotext-reading.
        let rerun = run(dir.path(), &["S-0001-v1"], &s);
        assert_eq!(rerun.exit, 0, "err: {:?}", rerun.err);
        let record2 = ExtractionToml::parse(
            &std::fs::read_to_string(text_dir.join("extraction.toml")).expect("read toml"),
        )
        .expect("parse toml");
        assert_eq!(record2.method.name(), "pdftotext-reading");

        // Negative controls: mismatched extension and unknown method refuse cleanly.
        let wrong_ext = run_with_method(dir.path(), &["S-0001-v1"], &s, Some("html-entities"));
        assert_eq!(wrong_ext.exit, 1);
        let unknown = run_with_method(dir.path(), &["S-0001-v1"], &s, Some("bogus-method"));
        assert_eq!(unknown.exit, 1);
    }

    #[test]
    fn pdf_extractor_survives_seeded_bytes() {
        let mut rng = super::rng::Rng::new(1);
        let extractor = PdftotextLayout::with_program("fieldbook-no-such-program");
        for i in 0..20 {
            let len = usize::try_from(rng.next_u64() % 257).unwrap_or(0);
            let bytes = rng.bytes(len);
            let res = extractor.extract(&bytes, "pdf");
            assert_eq!(
                res,
                Err(ExtractError::ToolMissing(
                    "fieldbook-no-such-program".to_owned()
                )),
                "iteration {i} failed"
            );
        }
    }

    #[test]
    fn missing_error_prints_one_line_naming_extractor_writes_no_folder_and_exits_1() {
        struct MissingExtractor;
        impl Extractor for MissingExtractor {
            fn id(&self) -> &'static str {
                "missing-test@1"
            }
            fn accepts(&self, _ext: &str, _head: &[u8]) -> bool {
                true
            }
            fn extract(&self, _bytes: &[u8], _ext: &str) -> Result<Extraction, ExtractError> {
                Err(ExtractError::Missing("staging folder"))
            }
        }

        let dir = corpus_with("S-0001-v1", "txt", &long_text());
        let outcome = run_inner(
            dir.path(),
            &["S-0001-v1"],
            &settings(),
            Some(&MissingExtractor),
            None,
        );
        assert_eq!(outcome.exit, 1);
        assert!(outcome.out.is_empty());
        assert_eq!(outcome.err.len(), 1);
        assert!(
            outcome.err[0].contains("missing-test@1"),
            "error line must name extractor: {}",
            outcome.err[0]
        );
        assert!(
            outcome.err[0].contains("missing staging folder"),
            "error line must explain missing dependency: {}",
            outcome.err[0]
        );
        assert!(
            !text_dir(dir.path(), "S-0001-v1").exists(),
            "must write no folder when extractor returns ExtractError::Missing"
        );
    }

    fn copy_dir_all(src: &Path, dst: &Path) {
        std::fs::create_dir_all(dst).expect("create dir");
        for entry in std::fs::read_dir(src).expect("read dir") {
            let entry = entry.expect("dir entry");
            let from = entry.path();
            let to = dst.join(entry.file_name());
            if from.is_dir() {
                copy_dir_all(&from, &to);
            } else {
                std::fs::copy(&from, &to).expect("copy file");
            }
        }
    }

    fn corpus_mini_with_csv(csv_bytes: &[u8]) -> tempfile::TempDir {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let tmp = tempfile::tempdir().expect("tempdir");
        copy_dir_all(&repo_root.join("tests/fixtures/corpus-mini"), tmp.path());

        let sha = fieldbook_core::hash::sha256_hex(csv_bytes);
        let sources_path = tmp.path().join("corpus/registers/sources.csv");
        let mut sources = std::fs::read_to_string(&sources_path).expect("read sources.csv");
        sources.push_str(&format!(
            "S-0099,1,synthetic-csv,Synthetic CSV table,Synthetic Board,primary_law,primary_evidence,A,\"Synthetic, no restrictions\",,,S-0099-v1.csv,{sha},2026-01-01,,2026-02-01,2026-02-01,active,,V2,public,,Synthetic test,,,,,\n"
        ));
        std::fs::write(&sources_path, sources).expect("write sources.csv");
        std::fs::write(
            tmp.path().join("corpus/sources/public/S-0099-v1.csv"),
            csv_bytes,
        )
        .expect("write S-0099-v1.csv");

        let claims_path = tmp.path().join("corpus/registers/claims.csv");
        let mut claims = std::fs::read_to_string(&claims_path).expect("read claims.csv");
        claims.push_str(
            "CL-EST-0099,est,fact,Synthetic washer price is 10.50.,2026-02-01,S-0099,1,record_key,rec 2,\"Washer, flat\",false,codex,unchecked,general_reference,proposed,observed,V2,,,,,,,,,,,,,,,,,,Synthetic test.\n",
        );
        std::fs::write(&claims_path, claims).expect("write claims.csv");
        tmp
    }

    #[test]
    fn csv_is_cut_into_windows() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let fix = repo_root.join("tests/fixtures/extract/csv-rows");
        let orig = std::fs::read(fix.join("original.csv")).expect("read original.csv");
        let dir = corpus_mini_with_csv(&orig);

        let outcome = run(dir.path(), &["S-0099-v1"], &settings());
        assert_eq!(outcome.exit, 0, "err: {:?}", outcome.err);

        let out_dir = text_dir(dir.path(), "S-0099-v1");
        for name in ["extraction.toml", "p0001.txt", "p0002.txt", "p0003.txt"] {
            let got = std::fs::read(out_dir.join(name)).expect("read output");
            let want = std::fs::read(fix.join("expected").join(name)).expect("read expected");
            assert_eq!(got, want, "file {name} differs from fixture");
        }
    }

    #[test]
    fn a_utf16_csv_gives_the_same_text() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let fix = repo_root.join("tests/fixtures/extract/csv-rows");
        let orig16 = std::fs::read(fix.join("original-utf16.csv")).expect("read original-utf16");
        let dir = corpus_mini_with_csv(&orig16);

        let outcome = run(dir.path(), &["S-0099-v1"], &settings());
        assert_eq!(outcome.exit, 0, "err: {:?}", outcome.err);

        let out_dir = text_dir(dir.path(), "S-0099-v1");
        for name in ["p0001.txt", "p0002.txt", "p0003.txt"] {
            let got = std::fs::read(out_dir.join(name)).expect("read output");
            let want = std::fs::read(fix.join("expected").join(name)).expect("read expected");
            assert_eq!(got, want, "UTF-16 text file {name} differs");
        }
    }

    #[test]
    fn rerun_keeps_window_rows() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let fix = repo_root.join("tests/fixtures/extract/csv-rows");
        let orig = std::fs::read(fix.join("original.csv")).expect("read original.csv");
        let dir = corpus_mini_with_csv(&orig);

        let first = run(dir.path(), &["S-0099-v1"], &settings());
        assert_eq!(first.exit, 0, "err: {:?}", first.err);

        // Change window_rows in extraction.toml to 25, then rerun extract.
        let toml_path = text_dir(dir.path(), "S-0099-v1").join("extraction.toml");
        let toml_text = std::fs::read_to_string(&toml_path).expect("read toml");
        std::fs::write(
            &toml_path,
            toml_text.replace("window_rows = 50", "window_rows = 25"),
        )
        .expect("write modified toml");

        let second = run(dir.path(), &["S-0099-v1"], &settings());
        assert_eq!(second.exit, 0, "err: {:?}", second.err);

        let reread = std::fs::read_to_string(&toml_path).expect("reread toml");
        let parsed = ExtractionToml::parse(&reread).expect("parse toml");
        assert_eq!(parsed.window_rows, Some(25));
        assert_eq!(parsed.page_count, 5);
    }

    #[test]
    fn a_csv_that_is_not_text_writes_nothing_and_exits_1() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let bad = std::fs::read(
            repo_root.join("tests/fixtures/extract/csv-rows/known-bad/windows-1252.csv"),
        )
        .expect("read windows-1252.csv");
        let dir = corpus_mini_with_csv(&bad);

        let outcome = run(dir.path(), &["S-0099-v1"], &settings());
        assert_eq!(outcome.exit, 1);
        assert!(
            outcome
                .err
                .iter()
                .any(|line| line.contains("csv-rows@1: not text; save as CSV UTF-8")),
            "unexpected err: {:?}",
            outcome.err
        );
        assert!(!text_dir(dir.path(), "S-0099-v1").exists());
    }

    #[test]
    fn a_table_over_the_limit_writes_nothing() {
        let mut csv = String::from("a\n");
        for _ in 0..=fieldbook_core::extraction::csv_rows::MAX_DATA_ROWS {
            csv.push_str("1\n");
        }
        let dir = corpus_mini_with_csv(csv.as_bytes());

        let outcome = run(dir.path(), &["S-0099-v1"], &settings());
        assert_eq!(outcome.exit, 1);
        assert!(
            outcome.err.iter().any(|line| line.contains("csv-rows@1:")),
            "unexpected err: {:?}",
            outcome.err
        );
        assert!(!text_dir(dir.path(), "S-0099-v1").exists());
    }

    #[test]
    fn csv_extraction_passes_check() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let fix = repo_root.join("tests/fixtures/extract/csv-rows");
        let orig = std::fs::read(fix.join("original.csv")).expect("read original.csv");
        let dir = corpus_mini_with_csv(&orig);

        let outcome = run(dir.path(), &["S-0099-v1"], &settings());
        assert_eq!(outcome.exit, 0, "err: {:?}", outcome.err);

        let today_str = std::fs::read_to_string(dir.path().join("TODAY"))
            .expect("read TODAY")
            .trim()
            .to_owned();
        let today = fieldbook_core::date::CivilDate::parse(&today_str).expect("parse TODAY");
        let mut tree = fieldbook_core::check::Tree::new();
        fn load_dir(root: &Path, dir: &Path, tree: &mut fieldbook_core::check::Tree) {
            for entry in std::fs::read_dir(dir).expect("read_dir") {
                let entry = entry.expect("entry");
                let path = entry.path();
                let rel = path
                    .strip_prefix(root)
                    .expect("strip prefix")
                    .to_string_lossy()
                    .replace('\\', "/");
                if path.is_dir() {
                    tree.insert_dir(&rel);
                    load_dir(root, &path, tree);
                } else {
                    tree.insert_bytes(&rel, std::fs::read(&path).expect("read file"));
                }
            }
        }
        tree.insert_dir("corpus");
        load_dir(dir.path(), &dir.path().join("corpus"), &mut tree);

        let report = fieldbook_core::check::run(
            &fieldbook_core::check::Host::new(tree, today),
            &fieldbook_core::check::Options::new(true),
        );
        assert!(
            report.is_ok(),
            "check --strict --today {today_str} failed:\n{}",
            report.render_text()
        );
    }

    fn corpus_mini_with_workbook(
        orig_bytes: &[u8],
        ext: &str,
        claims_extra: &str,
    ) -> tempfile::TempDir {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mini = repo_root.join("tests/fixtures/corpus-mini");
        let dir = tempfile::tempdir().expect("tempdir");
        copy_dir_all(&mini, dir.path());

        let sha = fieldbook_core::hash::sha256_hex(orig_bytes);
        let file_name = format!("S-0098-v1.{ext}");
        let orig_path = dir.path().join("corpus/sources/public").join(&file_name);
        std::fs::write(&orig_path, orig_bytes).expect("write workbook original");

        let sources_path = dir.path().join("corpus/registers/sources.csv");
        let mut sources = std::fs::read_to_string(&sources_path).expect("read sources.csv");
        sources.push_str(&format!(
            "S-0098,1,synthetic-xlsx,Synthetic Workbook,Synthetic Board,primary_law,primary_evidence,A,\"Synthetic, no restrictions\",,,{file_name},{sha},2026-01-01,,2026-02-01,2026-02-01,active,,V2,public,,Synthetic test,,,,,\n"
        ));
        std::fs::write(&sources_path, sources).expect("write sources.csv");

        if !claims_extra.is_empty() {
            let claims_path = dir.path().join("corpus/registers/claims.csv");
            let mut claims = std::fs::read_to_string(&claims_path).expect("read claims.csv");
            claims.push_str(claims_extra);
            std::fs::write(&claims_path, claims).expect("write claims.csv");
        }
        dir
    }

    #[test]
    fn a_workbook_is_cut_into_windows() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let fix = repo_root.join("tests/fixtures/extract/xlsx-sheets");
        let orig = std::fs::read(fix.join("original.xlsx")).expect("read original.xlsx");
        let dir = corpus_mini_with_workbook(&orig, "xlsx", "");

        let outcome = run(dir.path(), &["S-0098-v1"], &settings());
        assert_eq!(outcome.exit, 0, "err: {:?}", outcome.err);

        let tdir = text_dir(dir.path(), "S-0098-v1");
        for name in [
            "extraction.toml",
            "p0001.txt",
            "p0002.txt",
            "p0003.txt",
            "p0004.txt",
            "p0005.txt",
        ] {
            let actual = std::fs::read(tdir.join(name)).expect(name);
            let expected = std::fs::read(fix.join("expected").join(name)).expect(name);
            assert_eq!(actual, expected, "{name} byte mismatch");
        }
    }

    #[test]
    fn a_workbook_extraction_passes_check() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let fix = repo_root.join("tests/fixtures/extract/xlsx-sheets");
        let orig = std::fs::read(fix.join("original.xlsx")).expect("read original.xlsx");
        let claims_extra = "\
CL-EST-0098,est,fact,Synthetic workbook rate is 41.2.,2026-02-01,S-0098,1,sheet_cells,sheet Rates!C2,41.2,false,codex,unchecked,general_reference,proposed,observed,V2,,,,,,,,,,,,,,,,,,Synthetic test.
CL-EST-0099,est,fact,Synthetic workbook row 1 has break note.,2026-02-01,S-0098,1,record_key,rec Rates!1,First row with break,false,codex,unchecked,general_reference,proposed,observed,V2,,,,,,,,,,,,,,,,,,Synthetic test.
";
        let dir = corpus_mini_with_workbook(&orig, "xlsx", claims_extra);

        let outcome = run(dir.path(), &["S-0098-v1"], &settings());
        assert_eq!(outcome.exit, 0, "err: {:?}", outcome.err);

        let today_str = std::fs::read_to_string(dir.path().join("TODAY"))
            .expect("read TODAY")
            .trim()
            .to_owned();
        let today = fieldbook_core::date::CivilDate::parse(&today_str).expect("parse TODAY");
        let mut tree = fieldbook_core::check::Tree::new();
        fn load_dir(root: &Path, dir: &Path, tree: &mut fieldbook_core::check::Tree) {
            for entry in std::fs::read_dir(dir).expect("read_dir") {
                let entry = entry.expect("entry");
                let path = entry.path();
                let rel = path
                    .strip_prefix(root)
                    .expect("strip prefix")
                    .to_string_lossy()
                    .replace('\\', "/");
                if path.is_dir() {
                    tree.insert_dir(&rel);
                    load_dir(root, &path, tree);
                } else {
                    tree.insert_bytes(&rel, std::fs::read(&path).expect("read file"));
                }
            }
        }
        tree.insert_dir("corpus");
        load_dir(dir.path(), &dir.path().join("corpus"), &mut tree);
        let report = fieldbook_core::check::run(
            &fieldbook_core::check::Host::new(tree, today),
            &fieldbook_core::check::Options::new(true),
        );
        assert!(
            report.is_ok(),
            "check --strict --today {today_str} failed:\n{}",
            report.render_text()
        );
    }

    #[test]
    fn rerun_keeps_window_rows_for_a_workbook() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let fix = repo_root.join("tests/fixtures/extract/xlsx-sheets");
        let orig = std::fs::read(fix.join("original.xlsx")).expect("read original.xlsx");
        let dir = corpus_mini_with_workbook(&orig, "xlsx", "");

        let first = run(dir.path(), &["S-0098-v1"], &settings());
        assert_eq!(first.exit, 0, "err: {:?}", first.err);

        let toml_path = text_dir(dir.path(), "S-0098-v1").join("extraction.toml");
        let toml_text = std::fs::read_to_string(&toml_path).expect("read toml");
        std::fs::write(
            &toml_path,
            toml_text.replace("window_rows = 50", "window_rows = 25"),
        )
        .expect("write modified toml");

        let second = run(dir.path(), &["S-0098-v1"], &settings());
        assert_eq!(second.exit, 0, "err: {:?}", second.err);

        let reread = std::fs::read_to_string(&toml_path).expect("reread toml");
        let parsed = ExtractionToml::parse(&reread).expect("parse toml");
        assert_eq!(parsed.window_rows, Some(25));
        assert_eq!(parsed.page_count, 7);
    }

    #[test]
    fn an_xls_writes_nothing_and_exits_1_with_its_message() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let bad = std::fs::read(
            repo_root.join("tests/fixtures/extract/xlsx-sheets/known-bad/old-format.xls"),
        )
        .expect("read old-format.xls");
        let dir = corpus_mini_with_workbook(&bad, "xls", "");

        let outcome = run(dir.path(), &["S-0098-v1"], &settings());
        assert_eq!(outcome.exit, 1);
        assert!(
            outcome
                .err
                .iter()
                .any(|l| l.contains("xlsx-sheets@1:") && l.contains("save a copy as .xlsx")),
            "unexpected err: {:?}",
            outcome.err
        );
        assert!(!text_dir(dir.path(), "S-0098-v1").exists());
    }

    #[test]
    fn a_text_file_named_xlsx_writes_nothing_and_exits_1() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let bad = std::fs::read(
            repo_root.join("tests/fixtures/extract/xlsx-sheets/known-bad/not-a-zip.xlsx"),
        )
        .expect("read not-a-zip.xlsx");
        let dir = corpus_mini_with_workbook(&bad, "xlsx", "");

        let outcome = run(dir.path(), &["S-0098-v1"], &settings());
        assert_eq!(outcome.exit, 1);
        assert!(
            outcome.err.iter().any(|l| l.contains("xlsx-sheets@1:")),
            "unexpected err: {:?}",
            outcome.err
        );
        assert!(!text_dir(dir.path(), "S-0098-v1").exists());
    }

    #[test]
    fn a_workbook_over_the_limit_writes_nothing() {
        use std::io::Write;
        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("[Content_Types].xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#).unwrap();
            zw.start_file("_rels/.rels", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#).unwrap();
            zw.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#).unwrap();
            zw.start_file("xl/workbook.xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Big" sheetId="1" r:id="rId1"/></sheets></workbook>"#).unwrap();
            zw.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>H</t></is></c></row><row r="100002"><c r="A100002"><v>1</v></c></row></sheetData></worksheet>"#).unwrap();
            zw.finish().unwrap();
        }
        let dir = corpus_mini_with_workbook(&buf, "xlsx", "");

        let outcome = run(dir.path(), &["S-0098-v1"], &settings());
        assert_eq!(outcome.exit, 1);
        assert!(
            outcome.err.iter().any(|l| l.contains("xlsx-sheets@1:")),
            "unexpected err: {:?}",
            outcome.err
        );
        assert!(!text_dir(dir.path(), "S-0098-v1").exists());
    }

    #[test]
    fn sparse_workbook_extraction_stays_under_256_mib_rss() {
        use std::io::Write;
        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("[Content_Types].xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#).unwrap();
            zw.start_file("_rels/.rels", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#).unwrap();
            zw.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#).unwrap();
            zw.start_file("xl/workbook.xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sparse" sheetId="1" r:id="rId1"/></sheets></workbook>"#).unwrap();
            zw.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>H</t></is></c></row><row r="100001"><c r="A100001"><v>1</v></c></row></sheetData></worksheet>"#).unwrap();
            zw.finish().unwrap();
        }
        let rss_before = current_rss_bytes();
        let ext = XlsxSheets::default()
            .extract(&buf, "xlsx")
            .expect("extract sparse 100k");
        let rss_after = current_rss_bytes();
        assert_eq!(ext.pages.len(), 2000);
        if let (Some(before), Some(after)) = (rss_before, rss_after) {
            let delta = after.saturating_sub(before);
            let limit = 256u64 * 1024 * 1024 + buf.len() as u64;
            assert!(
                delta < limit,
                "sparse 100k workbook RSS delta {delta} bytes exceeded {limit} bytes"
            );
        }
    }

    fn current_rss_bytes() -> Option<u64> {
        #[cfg(target_os = "linux")]
        {
            let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
            let resident_pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
            Some(resident_pages.saturating_mul(4096))
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }
}
