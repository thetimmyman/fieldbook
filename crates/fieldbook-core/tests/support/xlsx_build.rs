//! Minimal synthetic OOXML `.xlsx` / `.xlsm` builder for tests (`extract-xlsx-sheets`).
//!
//! Writes OOXML XML parts by hand and zips them with `zip` so every edge case
//! (hidden/very-hidden sheets, chart sheets, manual calc, uncached formulas, 1904 epoch,
//! external links, malformed `vbaProject.bin`, lying `uniqueCount`, sparse far coordinates)
//! is explicit in Rust source with no opaque binary fixture.

#![expect(
    dead_code,
    clippy::expect_used,
    reason = "test-only synthetic OOXML builder shared by xlsx_sheets integration tests"
)]

use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// Visibility state of a worksheet in `xl/workbook.xml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetVisibility {
    Visible,
    Hidden,
    VeryHidden,
}

/// Kind of sheet in `xl/workbook.xml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetKind {
    Worksheet,
    Chartsheet,
}

/// One cell specification in a synthetic worksheet.
#[derive(Debug, Clone)]
pub enum CellSpec {
    SharedString(String),
    InlineString(String),
    Number(f64),
    Bool(bool),
    Date(f64),
    Error(&'static str),
    Formula {
        formula: String,
        cached: Option<String>,
        is_str: bool,
    },
}

/// One sheet specification.
#[derive(Debug, Clone)]
pub struct SheetSpec {
    pub name: String,
    pub visibility: SheetVisibility,
    pub kind: SheetKind,
    /// `(row_1based, col_1based, CellSpec)`
    pub cells: Vec<(u32, u32, CellSpec)>,
    pub merges: Vec<String>,
}

impl SheetSpec {
    pub fn worksheet(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            visibility: SheetVisibility::Visible,
            kind: SheetKind::Worksheet,
            cells: Vec::new(),
            merges: Vec::new(),
        }
    }

    pub fn chartsheet(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            visibility: SheetVisibility::Visible,
            kind: SheetKind::Chartsheet,
            cells: Vec::new(),
            merges: Vec::new(),
        }
    }

    pub fn hidden(mut self) -> Self {
        self.visibility = SheetVisibility::Hidden;
        self
    }

    pub fn very_hidden(mut self) -> Self {
        self.visibility = SheetVisibility::VeryHidden;
        self
    }

    pub fn cell(mut self, row: u32, col: u32, spec: CellSpec) -> Self {
        self.cells.push((row, col, spec));
        self
    }

    pub fn merge(mut self, range: impl Into<String>) -> Self {
        self.merges.push(range.into());
        self
    }
}

/// Synthetic workbook builder.
#[derive(Debug, Clone)]
pub struct WorkbookBuilder {
    pub sheets: Vec<SheetSpec>,
    pub calc_manual: bool,
    pub is_1904: bool,
    pub external_links: bool,
    pub vba_project: Option<Vec<u8>>,
    pub override_sst_unique_count: Option<u64>,
    pub raw_shared_strings_xml: Option<String>,
    pub compression: CompressionMethod,
}

impl Default for WorkbookBuilder {
    fn default() -> Self {
        Self {
            sheets: Vec::new(),
            calc_manual: false,
            is_1904: false,
            external_links: false,
            vba_project: None,
            override_sst_unique_count: None,
            raw_shared_strings_xml: None,
            compression: CompressionMethod::Deflated,
        }
    }
}

impl WorkbookBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sheet(mut self, spec: SheetSpec) -> Self {
        self.sheets.push(spec);
        self
    }

    pub fn calc_manual(mut self, v: bool) -> Self {
        self.calc_manual = v;
        self
    }

    pub fn with_1904(mut self, v: bool) -> Self {
        self.is_1904 = v;
        self
    }

    pub fn external_links(mut self, v: bool) -> Self {
        self.external_links = v;
        self
    }

    pub fn vba_project(mut self, bytes: Vec<u8>) -> Self {
        self.vba_project = Some(bytes);
        self
    }

    pub fn override_sst_unique_count(mut self, count: u64) -> Self {
        self.override_sst_unique_count = Some(count);
        self
    }

    pub fn raw_shared_strings_xml(mut self, xml: impl Into<String>) -> Self {
        self.raw_shared_strings_xml = Some(xml.into());
        self
    }

    pub fn uncompressed(mut self) -> Self {
        self.compression = CompressionMethod::Stored;
        self
    }

    /// Builds the workbook into ZIP parts `(path, bytes)` so tests can also mutate individual parts.
    pub fn build_parts(&self) -> Vec<(String, Vec<u8>)> {
        let mut shared_strings: Vec<String> = Vec::new();
        let mut sheet_xmls: Vec<(String, String, bool)> = Vec::new();

        for (idx, sheet) in self.sheets.iter().enumerate() {
            let num = idx + 1;
            match sheet.kind {
                SheetKind::Worksheet => {
                    let xml = build_worksheet_xml(sheet, &mut shared_strings);
                    sheet_xmls.push((format!("worksheets/sheet{num}.xml"), xml, false));
                }
                SheetKind::Chartsheet => {
                    let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><chartsheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>"#.to_owned();
                    sheet_xmls.push((format!("chartsheets/sheet{num}.xml"), xml, true));
                }
            }
        }

        let mut parts: Vec<(String, Vec<u8>)> = Vec::new();

        // [Content_Types].xml
        let mut ct = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#,
        );
        if !shared_strings.is_empty()
            || self.override_sst_unique_count.is_some()
            || self.raw_shared_strings_xml.is_some()
        {
            ct.push_str(r#"<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>"#);
        }
        for (target, _, is_chart) in &sheet_xmls {
            let kind = if *is_chart {
                "application/vnd.openxmlformats-officedocument.spreadsheetml.chartsheet+xml"
            } else {
                "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"
            };
            ct.push_str(&format!(
                r#"<Override PartName="/xl/{target}" ContentType="{kind}"/>"#
            ));
        }
        ct.push_str("</Types>");
        parts.push(("[Content_Types].xml".to_owned(), ct.into_bytes()));

        // _rels/.rels
        let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
        parts.push(("_rels/.rels".to_owned(), rels.as_bytes().to_vec()));

        // xl/_rels/workbook.xml.rels
        let mut wb_rels = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        );
        for (idx, (target, _, is_chart)) in sheet_xmls.iter().enumerate() {
            let rid = idx + 1;
            let rel_type = if *is_chart {
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet"
            } else {
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet"
            };
            wb_rels.push_str(&format!(
                r#"<Relationship Id="rId{rid}" Type="{rel_type}" Target="{target}"/>"#
            ));
        }
        let styles_rid = sheet_xmls.len() + 1;
        wb_rels.push_str(&format!(
            r#"<Relationship Id="rId{styles_rid}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#
        ));
        if !shared_strings.is_empty()
            || self.override_sst_unique_count.is_some()
            || self.raw_shared_strings_xml.is_some()
        {
            let ss_rid = styles_rid + 1;
            wb_rels.push_str(&format!(
                r#"<Relationship Id="rId{ss_rid}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>"#
            ));
        }
        wb_rels.push_str("</Relationships>");
        parts.push((
            "xl/_rels/workbook.xml.rels".to_owned(),
            wb_rels.into_bytes(),
        ));

        // xl/workbook.xml
        let mut wb = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
        );
        if self.is_1904 {
            wb.push_str(r#"<workbookPr date1904="1"/>"#);
        }
        wb.push_str("<sheets>");
        for (idx, sheet) in self.sheets.iter().enumerate() {
            let sid = idx + 1;
            let state = match sheet.visibility {
                SheetVisibility::Visible => "",
                SheetVisibility::Hidden => r#" state="hidden""#,
                SheetVisibility::VeryHidden => r#" state="veryHidden""#,
            };
            wb.push_str(&format!(
                r#"<sheet name="{}" sheetId="{sid}"{state} r:id="rId{sid}"/>"#,
                xml_escape(&sheet.name)
            ));
        }
        wb.push_str("</sheets>");
        if self.calc_manual {
            wb.push_str(r#"<calcPr calcId="191029" calcMode="manual"/>"#);
        } else {
            wb.push_str(r#"<calcPr calcId="191029" calcMode="auto"/>"#);
        }
        wb.push_str("</workbook>");
        parts.push(("xl/workbook.xml".to_owned(), wb.into_bytes()));

        // xl/styles.xml (xf 0 = General, xf 1 = numFmtId 14 yyyy-mm-dd date)
        let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font/></fonts><fills count="1"><fill/></fills><borders count="1"><border/></borders><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="14" fontId="0" fillId="0" borderId="0" applyNumberFormat="1"/></cellXfs></styleSheet>"#;
        parts.push(("xl/styles.xml".to_owned(), styles.as_bytes().to_vec()));

        // xl/sharedStrings.xml
        if let Some(raw_ss) = &self.raw_shared_strings_xml {
            parts.push((
                "xl/sharedStrings.xml".to_owned(),
                raw_ss.as_bytes().to_vec(),
            ));
        } else if !shared_strings.is_empty() || self.override_sst_unique_count.is_some() {
            let uc = self
                .override_sst_unique_count
                .unwrap_or(shared_strings.len() as u64);
            let mut ss = format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="{}" uniqueCount="{uc}">"#,
                shared_strings.len()
            );
            for s in &shared_strings {
                ss.push_str("<si><t xml:space=\"preserve\">");
                ss.push_str(&xml_escape(s));
                ss.push_str("</t></si>");
            }
            ss.push_str("</sst>");
            parts.push(("xl/sharedStrings.xml".to_owned(), ss.into_bytes()));
        }

        for (target, xml, _) in sheet_xmls {
            parts.push((format!("xl/{target}"), xml.into_bytes()));
        }

        if self.external_links {
            let ext_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><externalBook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rId1"/></externalLink>"#;
            parts.push((
                "xl/externalLinks/externalLink1.xml".to_owned(),
                ext_xml.as_bytes().to_vec(),
            ));
        }

        if let Some(vba) = &self.vba_project {
            parts.push(("xl/vbaProject.bin".to_owned(), vba.clone()));
        }

        parts
    }

    pub fn build(&self) -> Vec<u8> {
        let parts = self.build_parts();
        zip_parts(&parts, self.compression)
    }
}

pub fn zip_parts(parts: &[(String, Vec<u8>)], compression: CompressionMethod) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut zw = ZipWriter::new(Cursor::new(&mut buf));
        let opts = SimpleFileOptions::default().compression_method(compression);
        for (name, data) in parts {
            zw.start_file(name, opts).expect("start_file");
            zw.write_all(data).expect("write_all");
        }
        zw.finish().expect("finish");
    }
    buf
}

fn build_worksheet_xml(sheet: &SheetSpec, shared_strings: &mut Vec<String>) -> String {
    let mut rows: std::collections::BTreeMap<u32, Vec<(u32, &CellSpec)>> =
        std::collections::BTreeMap::new();
    for (r, c, spec) in &sheet.cells {
        rows.entry(*r).or_default().push((*c, spec));
    }
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#,
    );
    for (r, mut cols) in rows {
        cols.sort_by_key(|(c, _)| *c);
        xml.push_str(&format!(r#"<row r="{r}">"#));
        for (c, spec) in cols {
            let cell_ref = format!("{}{r}", col_letters(c));
            match spec {
                CellSpec::SharedString(s) => {
                    let idx = shared_strings.len();
                    shared_strings.push(s.clone());
                    xml.push_str(&format!(r#"<c r="{cell_ref}" t="s"><v>{idx}</v></c>"#));
                }
                CellSpec::InlineString(s) => {
                    xml.push_str(&format!(
                        r#"<c r="{cell_ref}" t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#,
                        xml_escape(s)
                    ));
                }
                CellSpec::Number(n) => {
                    xml.push_str(&format!(r#"<c r="{cell_ref}"><v>{n}</v></c>"#));
                }
                CellSpec::Bool(b) => {
                    let v = if *b { 1 } else { 0 };
                    xml.push_str(&format!(r#"<c r="{cell_ref}" t="b"><v>{v}</v></c>"#));
                }
                CellSpec::Date(serial) => {
                    xml.push_str(&format!(r#"<c r="{cell_ref}" s="1"><v>{serial}</v></c>"#));
                }
                CellSpec::Error(e) => {
                    xml.push_str(&format!(
                        r#"<c r="{cell_ref}" t="e"><v>{}</v></c>"#,
                        xml_escape(e)
                    ));
                }
                CellSpec::Formula {
                    formula,
                    cached,
                    is_str,
                } => {
                    let t_attr = if *is_str { r#" t="str""# } else { "" };
                    xml.push_str(&format!(
                        r#"<c r="{cell_ref}"{t_attr}><f>{}</f>"#,
                        xml_escape(formula)
                    ));
                    if let Some(val) = cached {
                        xml.push_str(&format!("<v>{}</v>", xml_escape(val)));
                    }
                    xml.push_str("</c>");
                }
            }
        }
        xml.push_str("</row>");
    }
    xml.push_str("</sheetData>");
    if !sheet.merges.is_empty() {
        xml.push_str(&format!(r#"<mergeCells count="{}">"#, sheet.merges.len()));
        for m in &sheet.merges {
            xml.push_str(&format!(r#"<mergeCell ref="{}"/>"#, xml_escape(m)));
        }
        xml.push_str("</mergeCells>");
    }
    xml.push_str("</worksheet>");
    xml
}

pub fn col_letters(mut col_1: u32) -> String {
    let mut chars = Vec::new();
    while col_1 > 0 {
        let rem = (col_1 - 1) % 26;
        chars.push((b'A' + rem as u8) as char);
        col_1 = (col_1 - 1) / 26;
    }
    chars.reverse();
    chars.into_iter().collect()
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}
