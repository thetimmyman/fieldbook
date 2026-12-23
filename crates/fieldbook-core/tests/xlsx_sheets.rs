//! Integration tests for `xlsx-sheets@1` (`extract-xlsx-sheets`).

#[path = "support/xlsx_build.rs"]
mod xlsx_build;

#[path = "../../../tests/support/rng.rs"]
mod rng;

use fieldbook_core::assist::{CiteStatus, ViewEvidence, check_facts, cite_facts};
use fieldbook_core::audit::Now;
use fieldbook_core::authz::ReadableStores;
use fieldbook_core::check::{Host, Options, Tree, load};
use fieldbook_core::date::CivilDate;
use fieldbook_core::egress::{Decision, Dest, LabelledView, Shipped, check as egress_check};
use fieldbook_core::extraction::xlsx_sheets::facts::is_semantically_allowed;
use fieldbook_core::extraction::xlsx_sheets::{Limits, WorkbookRefusal, XlsxSheets};
use fieldbook_core::extraction::{ExtractError, Extractor, WORKBOOK_FLAGS, WorkbookFlag};
use fieldbook_core::policy::EffectivePolicy;
use xlsx_build::{CellSpec, SheetSpec, WorkbookBuilder, zip_parts};
use zip::CompressionMethod;

fn make_sheet_with_rows(name: &str, data_rows: u32) -> SheetSpec {
    let mut s = SheetSpec::worksheet(name)
        .cell(1, 1, CellSpec::SharedString("ColA".to_owned()))
        .cell(1, 2, CellSpec::SharedString("ColB".to_owned()));
    for r in 1..=data_rows {
        s = s
            .cell(r + 1, 1, CellSpec::SharedString(format!("R{r}")))
            .cell(r + 1, 2, CellSpec::Number(f64::from(r)));
    }
    s
}

#[test]
fn a_sheet_of_120_rows_makes_windows_of_50_50_20() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("Rates", 120))
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.pages.len(), 3);
    assert_eq!(ext.pages[0].text.lines().count(), 51);
    assert_eq!(ext.pages[1].text.lines().count(), 51);
    assert_eq!(ext.pages[2].text.lines().count(), 21);
    let tbl = ext.table.expect("table");
    assert_eq!(tbl.row_count, 120);
    assert_eq!(tbl.sheets[0].first, 1);
    assert_eq!(tbl.sheets[0].last, 3);
    assert_eq!(tbl.sheets[0].rows, 120);
}

#[test]
fn every_window_starts_with_the_sheets_header() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("Rates", 120))
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    for p in &ext.pages {
        assert_eq!(p.text.lines().next(), Some("ColA\tColB"));
    }
}

#[test]
fn sheets_are_read_in_tab_order_and_never_share_a_window() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("Zebra", 2))
        .sheet(make_sheet_with_rows("Alpha", 3))
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.pages.len(), 2);
    let tbl = ext.table.expect("table");
    assert_eq!(tbl.sheets[0].name, "Zebra");
    assert_eq!((tbl.sheets[0].first, tbl.sheets[0].last), (1, 1));
    assert_eq!(tbl.sheets[1].name, "Alpha");
    assert_eq!((tbl.sheets[1].first, tbl.sheets[1].last), (2, 2));
}

#[test]
fn row_count_is_the_sum_over_the_sheets() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("S1", 10))
        .sheet(make_sheet_with_rows("S2", 25))
        .sheet(SheetSpec::worksheet("Empty"))
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.table.expect("table").row_count, 35);
}

#[test]
fn columns_is_the_widest_row() {
    let sheet = SheetSpec::worksheet("Wide")
        .cell(1, 1, CellSpec::SharedString("A".to_owned()))
        .cell(2, 5, CellSpec::Number(99.0));
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.table.expect("table").sheets[0].columns, 5);
}

#[test]
fn a_header_only_sheet_has_one_window_and_no_rows() {
    let sheet = SheetSpec::worksheet("HdrOnly")
        .cell(1, 1, CellSpec::SharedString("H1".to_owned()))
        .cell(1, 2, CellSpec::SharedString("H2".to_owned()));
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.pages.len(), 1);
    assert_eq!(ext.pages[0].text, "H1\tH2\n");
    let tbl = ext.table.expect("table");
    assert_eq!(tbl.row_count, 0);
    assert_eq!(tbl.sheets[0].rows, 0);
    assert_eq!(tbl.sheets[0].columns, 2);
}

#[test]
fn an_empty_sheet_has_one_window_with_an_empty_header() {
    let bytes = WorkbookBuilder::new()
        .sheet(SheetSpec::worksheet("Blank"))
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.pages.len(), 1);
    assert_eq!(ext.pages[0].text, "\n");
    let tbl = ext.table.expect("table");
    assert_eq!(tbl.sheets[0].rows, 0);
    assert_eq!(tbl.sheets[0].columns, 0);
}

#[test]
fn blank_rows_are_kept_so_the_row_arithmetic_holds() {
    let sheet = SheetSpec::worksheet("Gaps")
        .cell(1, 1, CellSpec::SharedString("H".to_owned()))
        .cell(2, 1, CellSpec::SharedString("r1".to_owned()))
        .cell(5, 1, CellSpec::SharedString("r4".to_owned()));
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.pages[0].text, "H\nr1\n\n\nr4\n");
    assert_eq!(ext.table.expect("table").sheets[0].rows, 4);
}

#[test]
fn trailing_empty_cells_are_trimmed_and_leading_ones_are_kept() {
    let sheet = SheetSpec::worksheet("Lead")
        .cell(1, 1, CellSpec::SharedString("A".to_owned()))
        .cell(2, 3, CellSpec::SharedString("C2".to_owned()))
        .cell(2, 5, CellSpec::SharedString(String::new()));
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.pages[0].text, "A\n\t\tC2\n");
}

#[test]
fn a_hidden_sheet_is_read_and_marked() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("Visible", 1))
        .sheet(make_sheet_with_rows("Secret", 1).hidden())
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    let tbl = ext.table.expect("table");
    assert!(!tbl.sheets[0].hidden);
    assert!(tbl.sheets[1].hidden);
    assert_eq!(tbl.sheets[1].name, "Secret");
}

#[test]
fn a_very_hidden_sheet_is_marked_hidden() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("VerySecret", 1).very_hidden())
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert!(ext.table.expect("table").sheets[0].hidden);
}

#[test]
fn a_chart_sheet_is_skipped() {
    let bytes = WorkbookBuilder::new()
        .sheet(SheetSpec::chartsheet("Chart1"))
        .sheet(make_sheet_with_rows("Data", 2))
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    let tbl = ext.table.expect("table");
    assert_eq!(tbl.sheets.len(), 1);
    assert_eq!(tbl.sheets[0].name, "Data");
}

#[test]
fn a_workbook_with_no_worksheet_is_missing() {
    let bytes = WorkbookBuilder::new()
        .sheet(SheetSpec::chartsheet("ChartOnly"))
        .build();
    assert_eq!(
        XlsxSheets::default().extract(&bytes, "xlsx"),
        Err(ExtractError::Missing("worksheet"))
    );
}

#[test]
fn a_merged_range_has_its_value_in_the_top_left_cell() {
    let sheet = SheetSpec::worksheet("Merged")
        .cell(1, 1, CellSpec::SharedString("H1".to_owned()))
        .cell(1, 2, CellSpec::SharedString("H2".to_owned()))
        .cell(2, 1, CellSpec::SharedString("TopLeft".to_owned()))
        .merge("A2:B2");
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.pages[0].text, "H1\tH2\nTopLeft\n");
}

#[test]
fn a_formula_gives_its_saved_result_and_never_its_text() {
    let sheet = SheetSpec::worksheet("Calc")
        .cell(1, 1, CellSpec::SharedString("Total".to_owned()))
        .cell(
            2,
            1,
            CellSpec::Formula {
                formula: "SUM(B1:B9)".to_owned(),
                cached: Some("42.5".to_owned()),
                is_str: false,
            },
        );
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.pages[0].text, "Total\n42.5\n");
    assert!(!ext.pages[0].text.contains("SUM"));
}

#[test]
fn a_formula_without_a_saved_result_is_empty_and_flagged() {
    let sheet = SheetSpec::worksheet("Uncached")
        .cell(1, 1, CellSpec::SharedString("A".to_owned()))
        .cell(1, 2, CellSpec::SharedString("B".to_owned()))
        .cell(
            2,
            1,
            CellSpec::Formula {
                formula: "1+1".to_owned(),
                cached: None,
                is_str: false,
            },
        )
        .cell(2, 2, CellSpec::Number(7.0));
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.pages[0].text, "A\tB\n\t7\n");
    let flags = ext.table.expect("table").flags;
    assert_eq!(
        flags,
        vec![WorkbookFlag::Formulas, WorkbookFlag::UncachedFormulas]
    );
}

#[test]
fn formulas_set_the_formulas_flag() {
    let sheet = SheetSpec::worksheet("F")
        .cell(1, 1, CellSpec::SharedString("H".to_owned()))
        .cell(
            2,
            1,
            CellSpec::Formula {
                formula: "2*3".to_owned(),
                cached: Some("6".to_owned()),
                is_str: false,
            },
        );
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(
        ext.table.expect("table").flags,
        vec![WorkbookFlag::Formulas]
    );
}

#[test]
fn manual_calculation_with_formulas_sets_calc_manual() {
    let sheet = SheetSpec::worksheet("M")
        .cell(1, 1, CellSpec::SharedString("H".to_owned()))
        .cell(
            2,
            1,
            CellSpec::Formula {
                formula: "2*3".to_owned(),
                cached: Some("6".to_owned()),
                is_str: false,
            },
        );
    let bytes = WorkbookBuilder::new()
        .calc_manual(true)
        .sheet(sheet)
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(
        ext.table.expect("table").flags,
        vec![WorkbookFlag::Formulas, WorkbookFlag::CalcManual]
    );
}

#[test]
fn manual_calculation_without_formulas_sets_no_flag() {
    let bytes = WorkbookBuilder::new()
        .calc_manual(true)
        .sheet(make_sheet_with_rows("Plain", 2))
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert!(ext.table.expect("table").flags.is_empty());
}

#[test]
fn a_workbook_without_formulas_has_no_flags() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("Plain", 2))
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert!(ext.table.expect("table").flags.is_empty());
}

#[test]
fn all_flags_appear_in_canonical_order() {
    let sheet = SheetSpec::worksheet("All")
        .cell(1, 1, CellSpec::SharedString("H".to_owned()))
        .cell(
            2,
            1,
            CellSpec::Formula {
                formula: "1+1".to_owned(),
                cached: None,
                is_str: false,
            },
        );
    let bytes = WorkbookBuilder::new()
        .calc_manual(true)
        .external_links(true)
        .sheet(sheet)
        .build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    let expected: Vec<WorkbookFlag> = WORKBOOK_FLAGS.iter().map(|&(f, _, _)| f).collect();
    assert_eq!(ext.table.expect("table").flags, expected);
}

#[test]
fn external_link_parts_set_external_links_and_are_not_followed() {
    let bytes = WorkbookBuilder::new()
        .external_links(true)
        .sheet(make_sheet_with_rows("Links", 2))
        .build();
    let mut opened = 0usize;
    let (res, log) = XlsxSheets::default().extract_observed(&bytes, "xlsx", &mut || opened += 1);
    let ext = res.expect("extract");
    assert_eq!(opened, 1);
    assert_eq!(
        ext.table.expect("table").flags,
        vec![WorkbookFlag::ExternalLinks]
    );
    assert!(
        log.disallowed_reads.is_empty(),
        "disallowed reads: {:?}",
        log.disallowed_reads
    );
    assert!(
        !log.entries_read
            .iter()
            .any(|e| e.to_ascii_lowercase().starts_with("xl/externallinks/")),
        "external link part must never be semantically read: {:?}",
        log.entries_read
    );
}

#[test]
fn a_macro_project_is_never_opened() {
    let bytes = WorkbookBuilder::new()
        .vba_project(vec![0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0xFF, 0x13, 0x37])
        .sheet(make_sheet_with_rows("MacroBook", 2))
        .build();
    let mut opened = 0usize;
    let (res, log) = XlsxSheets::default().extract_observed(&bytes, "xlsm", &mut || opened += 1);
    let ext = res.expect("extract");
    assert_eq!(opened, 1);
    assert_eq!(ext.pages.len(), 1);
    assert!(
        log.disallowed_reads.is_empty(),
        "disallowed reads: {:?}",
        log.disallowed_reads
    );
    assert!(
        !log.entries_read
            .iter()
            .any(|e| e.to_ascii_lowercase().contains("vbaproject")),
        "vbaProject.bin must never be semantically opened: {:?}",
        log.entries_read
    );
    assert!(
        log.entries_read.iter().all(|e| is_semantically_allowed(e)),
        "all semantic reads must be allowlisted: {:?}",
        log.entries_read
    );
}

#[test]
fn dates_are_written_as_iso_text() {
    let sheet_1900 = SheetSpec::worksheet("D1900")
        .cell(1, 1, CellSpec::SharedString("Date".to_owned()))
        .cell(2, 1, CellSpec::Date(45123.0));
    let b1900 = WorkbookBuilder::new().sheet(sheet_1900).build();
    let e1900 = XlsxSheets::default().extract(&b1900, "xlsx").expect("1900");
    assert_eq!(e1900.pages[0].text, "Date\n2023-07-16\n");

    let sheet_1904 = SheetSpec::worksheet("D1904")
        .cell(1, 1, CellSpec::SharedString("Date".to_owned()))
        .cell(2, 1, CellSpec::Date(43661.0));
    let b1904 = WorkbookBuilder::new()
        .with_1904(true)
        .sheet(sheet_1904)
        .build();
    let e1904 = XlsxSheets::default().extract(&b1904, "xlsx").expect("1904");
    assert_eq!(e1904.pages[0].text, "Date\n2023-07-16\n");
}

#[test]
fn shared_strings_and_inline_strings_both_read() {
    let sheet = SheetSpec::worksheet("Strs")
        .cell(1, 1, CellSpec::SharedString("Shared".to_owned()))
        .cell(1, 2, CellSpec::InlineString("Inline".to_owned()))
        .cell(2, 1, CellSpec::SharedString("Hello".to_owned()))
        .cell(2, 2, CellSpec::InlineString("World".to_owned()));
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("extract");
    assert_eq!(ext.pages[0].text, "Shared\tInline\nHello\tWorld\n");
}

#[test]
fn an_xlsm_is_read_like_an_xlsx() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("M", 2))
        .build();
    let xlsx = XlsxSheets::default().extract(&bytes, "xlsx").expect("xlsx");
    let xlsm = XlsxSheets::default().extract(&bytes, "xlsm").expect("xlsm");
    assert_eq!(xlsx, xlsm);
}

#[test]
fn an_xls_is_refused_with_its_message() {
    let bytes =
        include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/known-bad/old-format.xls");
    let err = XlsxSheets::default()
        .extract(bytes, "xls")
        .expect_err("must refuse xls");
    assert_eq!(err, ExtractError::NotWorkbook(WorkbookRefusal::OldFormat));
    assert!(err.to_string().contains("save a copy as .xlsx"));
}

#[test]
fn an_xlsb_is_refused_with_its_message() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("B", 1))
        .build();
    let err = XlsxSheets::default()
        .extract(&bytes, "xlsb")
        .expect_err("must refuse xlsb");
    assert_eq!(err, ExtractError::NotWorkbook(WorkbookRefusal::Binary));
    assert!(err.to_string().contains("binary .xlsb"));
}

#[test]
fn a_password_protected_workbook_is_refused() {
    let mut cfbf = vec![0u8; 512];
    cfbf[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    let err = XlsxSheets::default()
        .extract(&cfbf, "xlsx")
        .expect_err("must refuse password-protected CFBF");
    assert_eq!(err, ExtractError::NotWorkbook(WorkbookRefusal::OldFormat));
}

#[test]
fn more_than_100000_rows_is_too_large() {
    let sheet = SheetSpec::worksheet("TooManyRows")
        .cell(1, 1, CellSpec::SharedString("H".to_owned()))
        .cell(100_002, 1, CellSpec::Number(1.0));
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    assert!(matches!(
        XlsxSheets::default().extract(&bytes, "xlsx"),
        Err(ExtractError::TooLarge { .. })
    ));
}

#[test]
fn more_than_5000000_cells_is_too_large() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("C", 10))
        .build();
    let mut limits = Limits::DEFAULT;
    limits.cells = 5;
    assert!(matches!(
        XlsxSheets::with_limits(50, limits).extract(&bytes, "xlsx"),
        Err(ExtractError::TooLarge { .. })
    ));
}

#[test]
fn more_than_9999_windows_is_too_large() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("W", 10))
        .build();
    let mut limits = Limits::DEFAULT;
    limits.windows = 2;
    assert!(matches!(
        XlsxSheets::with_limits(2, limits).extract(&bytes, "xlsx"),
        Err(ExtractError::TooLarge { .. })
    ));
}

#[test]
fn a_sparse_cell_far_down_is_too_large_and_not_a_million_blank_lines() {
    let sheet = SheetSpec::worksheet("Sparse")
        .cell(1, 1, CellSpec::SharedString("H".to_owned()))
        .cell(1_000_000, 1, CellSpec::Number(1.0));
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    assert!(matches!(
        XlsxSheets::default().extract(&bytes, "xlsx"),
        Err(ExtractError::TooLarge { .. })
    ));
}

#[test]
fn same_input_same_output() {
    let bytes = include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/original.xlsx");
    let a = XlsxSheets::default().extract(bytes, "xlsx").expect("first");
    let b = XlsxSheets::default()
        .extract(bytes, "xlsx")
        .expect("second");
    assert_eq!(a, b);
}

#[test]
fn sparse_columns_refuse_before_padding() {
    // Cell at column 2000 (well over default 1024 and small injected limit 8).
    let sheet = SheetSpec::worksheet("FarCol")
        .cell(1, 1, CellSpec::SharedString("H".to_owned()))
        .cell(2, 2000, CellSpec::Number(1.0));
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    assert!(matches!(
        XlsxSheets::default().extract(&bytes, "xlsx"),
        Err(ExtractError::TooLarge { .. })
    ));

    // Also under a small injected output_bytes limit: a cell at column 50 with 49 tabs
    // must be refused before padding.
    let sheet2 = SheetSpec::worksheet("PadCol")
        .cell(1, 1, CellSpec::SharedString("H".to_owned()))
        .cell(2, 50, CellSpec::SharedString("X".to_owned()));
    let bytes2 = WorkbookBuilder::new().sheet(sheet2).build();
    let mut limits = Limits::DEFAULT;
    limits.output_bytes = 30;
    assert!(matches!(
        XlsxSheets::with_limits(50, limits).extract(&bytes2, "xlsx"),
        Err(ExtractError::TooLarge { .. })
    ));
}

#[test]
fn repeated_headers_count_toward_total() {
    let long_hdr = "H".repeat(60);
    let mut sheet = SheetSpec::worksheet("Hdrs").cell(1, 1, CellSpec::SharedString(long_hdr));
    for r in 1..=10 {
        sheet = sheet.cell(r + 1, 1, CellSpec::Number(f64::from(r)));
    }
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    // With window_rows = 2 -> 5 windows -> header repeated 5 times = 305 bytes alone.
    let mut limits = Limits::DEFAULT;
    limits.output_bytes = 250;
    assert!(matches!(
        XlsxSheets::with_limits(2, limits).extract(&bytes, "xlsx"),
        Err(ExtractError::TooLarge { .. })
    ));
}

#[test]
fn huge_cell_text_is_bounded() {
    let big = "x".repeat(200);
    let sheet = SheetSpec::worksheet("BigCell")
        .cell(1, 1, CellSpec::SharedString("H".to_owned()))
        .cell(2, 1, CellSpec::InlineString(big));
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    let mut limits = Limits::DEFAULT;
    limits.cell_text_bytes = 64;
    assert!(matches!(
        XlsxSheets::with_limits(50, limits).extract(&bytes, "xlsx"),
        Err(ExtractError::TooLarge { .. })
    ));
}

#[test]
fn output_limit_is_global_across_sheets() {
    let bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("S1", 5))
        .sheet(make_sheet_with_rows("S2", 5))
        .build();
    let full = XlsxSheets::default().extract(&bytes, "xlsx").expect("full");
    let s1_bytes = full.pages[0].text.len() as u64;
    let total_bytes: u64 = full.pages.iter().map(|p| p.text.len() as u64).sum();
    assert!(total_bytes > s1_bytes);

    let mut limits = Limits::DEFAULT;
    limits.output_bytes = s1_bytes + 1;
    assert!(matches!(
        XlsxSheets::with_limits(50, limits).extract(&bytes, "xlsx"),
        Err(ExtractError::TooLarge { .. })
    ));
}

#[test]
fn shared_string_count_is_bounded_before_calamine() {
    // 1. Normal workbook succeeds and opens calamine.
    let ok_bytes = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("Ok", 2))
        .build();
    let mut ok_opened = 0usize;
    let (ok_res, _) =
        XlsxSheets::default().extract_observed(&ok_bytes, "xlsx", &mut || ok_opened += 1);
    assert!(ok_res.is_ok());
    assert_eq!(ok_opened, 1);

    // 2. Small readable workbook declaring a huge uniqueCount (10_000_000) is refused
    //    BEFORE calamine is ever constructed.
    let lying_count = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("Lie", 1))
        .override_sst_unique_count(10_000_000)
        .build();
    let mut lie_opened = 0usize;
    let (lie_res, _) =
        XlsxSheets::default().extract_observed(&lying_count, "xlsx", &mut || lie_opened += 1);
    assert!(matches!(lie_res, Err(ExtractError::TooLarge { .. })));
    assert_eq!(
        lie_opened, 0,
        "calamine must not be opened on preflight refusal"
    );

    // 3. Oversized decoded shared string under injected cell_text_bytes limit.
    let big_ss = WorkbookBuilder::new()
        .sheet(SheetSpec::worksheet("BigSS").cell(1, 1, CellSpec::SharedString("A".repeat(120))))
        .build();
    let mut limits = Limits::DEFAULT;
    limits.cell_text_bytes = 64;
    let mut big_opened = 0usize;
    let (big_res, _) =
        XlsxSheets::with_limits(50, limits)
            .extract_observed(&big_ss, "xlsx", &mut || big_opened += 1);
    assert!(matches!(big_res, Err(ExtractError::TooLarge { .. })));
    assert_eq!(big_opened, 0);

    // 4. Checked overflow on uniqueCount * size_of::<String>().
    let overflow_ss = WorkbookBuilder::new()
        .sheet(make_sheet_with_rows("Ov", 1))
        .override_sst_unique_count(u64::MAX)
        .build();
    let mut ov_limits = Limits::DEFAULT;
    ov_limits.cells = u64::MAX;
    let mut ov_opened = 0usize;
    let (ov_res, _) =
        XlsxSheets::with_limits(50, ov_limits)
            .extract_observed(&overflow_ss, "xlsx", &mut || ov_opened += 1);
    assert!(matches!(
        ov_res,
        Err(ExtractError::TooLarge { bytes: u64::MAX })
    ));
    assert_eq!(ov_opened, 0);
}

#[test]
fn random_and_mutated_bytes_never_panic() {
    let mut r = rng::Rng::new(1);
    let ext = XlsxSheets::default();

    for _ in 0..200 {
        let len = (r.next_u64() % 513) as usize;
        let bytes = r.bytes(len);
        let _ = ext.extract(&bytes, "xlsx");
    }

    let fixture = include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/original.xlsx");
    let cut = &fixture[..fixture.len().min(512)];
    let _ = ext.extract(cut, "xlsx");

    // Build a sample workbook uncompressed and mutate each byte of workbook, styles,
    // sharedStrings, and sheet1 once flipped and once deleted.
    let parts = WorkbookBuilder::new()
        .uncompressed()
        .sheet(
            SheetSpec::worksheet("Sample")
                .cell(1, 1, CellSpec::SharedString("H".to_owned()))
                .cell(2, 1, CellSpec::Number(41.2))
                .cell(2, 2, CellSpec::Date(45123.0)),
        )
        .build_parts();

    let targets = [
        "xl/workbook.xml",
        "xl/styles.xml",
        "xl/sharedStrings.xml",
        "xl/worksheets/sheet1.xml",
    ];
    for target in targets {
        let idx = parts
            .iter()
            .position(|(name, _)| name == target)
            .expect("target part exists");
        let orig = parts[idx].1.clone();
        // Flip and delete a deterministic stride across the part (every byte for small parts).
        for b_idx in 0..orig.len() {
            let mut flipped = parts.clone();
            flipped[idx].1[b_idx] ^= 0xFF;
            let z1 = zip_parts(&flipped, CompressionMethod::Stored);
            let _ = ext.extract(&z1, "xlsx");

            let mut deleted = parts.clone();
            deleted[idx].1.remove(b_idx);
            let z2 = zip_parts(&deleted, CompressionMethod::Stored);
            let _ = ext.extract(&z2, "xlsx");
        }
    }
}

#[test]
fn cite_check_sheet_range_outside_the_sheet_is_broken_locator() {
    let mut tree = Tree::new();
    tree.insert_bytes(
        "corpus/corpus.toml",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/corpus.toml"),
    );
    tree.insert_bytes(
        "corpus/ASSISTANT.md",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/ASSISTANT.md"),
    );
    tree.insert_bytes(
        "corpus/changes.md",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/changes.md"),
    );
    tree.insert_bytes(
        "corpus/registers/sources.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/sources.csv"),
    );
    tree.insert_bytes(
        "corpus/registers/claims.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/claims.csv"),
    );
    tree.insert_bytes(
        "corpus/registers/questions.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/questions.csv"),
    );
    tree.insert_bytes(
        "corpus/registers/conflicts.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/conflicts.csv"),
    );
    tree.insert_bytes(
        "corpus/registers/glossary.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/glossary.csv"),
    );

    // Attach the fixture workbook extraction to S-0001-v1.
    tree.insert_bytes(
        "corpus/sources/text/S-0001-v1/extraction.toml",
        include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/expected/extraction.toml"),
    );
    tree.insert_bytes(
        "corpus/sources/text/S-0001-v1/p0001.txt",
        include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/expected/p0001.txt"),
    );
    tree.insert_bytes(
        "corpus/sources/text/S-0001-v1/p0002.txt",
        include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/expected/p0002.txt"),
    );
    tree.insert_bytes(
        "corpus/sources/text/S-0001-v1/p0003.txt",
        include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/expected/p0003.txt"),
    );
    tree.insert_bytes(
        "corpus/sources/text/S-0001-v1/p0004.txt",
        include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/expected/p0004.txt"),
    );
    tree.insert_bytes(
        "corpus/sources/text/S-0001-v1/p0005.txt",
        include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/expected/p0005.txt"),
    );

    let today = CivilDate::parse("2026-06-01").expect("date");
    let host = Host::new(tree, today);
    let (model, _) = load(&host, &Options::default());
    let eff = EffectivePolicy::floor(false);
    let now = Now::new(today, 0).expect("now");
    let Decision::Allowed(allowed) =
        egress_check(&eff, &Dest::Handoff, None, None, now, Shipped::Never)
    else {
        panic!("handoff decision must be allowed");
    };
    let view = LabelledView::new(&model, &allowed, &ReadableStores::corpus());
    let facts = cite_facts(&view);
    let ev = ViewEvidence::new(&view);

    // Rates has 120 data rows (sheet rows 1..=121) and 6 columns (A..=F).
    let ok_report = check_facts(
        &facts,
        &ev,
        "The last cell is in range [@S-0001-v1, sheet Rates!A2:F121].",
        None,
    );
    assert_eq!(ok_report.lines.len(), 1);
    assert_ne!(ok_report.lines[0].verdict.status, CiteStatus::BrokenLocator);

    let bad_row = check_facts(
        &facts,
        &ev,
        "Row 122 is past the sheet [@S-0001-v1, sheet Rates!A2:F122].",
        None,
    );
    assert_eq!(bad_row.lines[0].verdict.status, CiteStatus::BrokenLocator);

    let bad_col = check_facts(
        &facts,
        &ev,
        "Column G is past the sheet [@S-0001-v1, sheet Rates!A2:G10].",
        None,
    );
    assert_eq!(bad_col.lines[0].verdict.status, CiteStatus::BrokenLocator);
}

fn zip_raw(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let owned: Vec<(String, Vec<u8>)> = parts
        .iter()
        .map(|&(k, v)| (k.to_owned(), v.to_vec()))
        .collect();
    zip_parts(&owned, CompressionMethod::Deflated)
}

#[test]
fn sst_preflight_closing_rph_does_not_bypass_si_limit() {
    // Regression for closing-tag stripping bug: `</rPh>` must exit phonetic skip mode
    // so subsequent `<t>` text and oversized `<si>` entries are still enforced before calamine.
    let mut sst = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
    );
    sst.push_str("<si><rPh sb=\"0\" eb=\"1\"><t>a</t></rPh><t>");
    for _ in 0..400 {
        sst.push('X');
    }
    sst.push_str("</t></si></sst>");

    let bytes = zip_raw(&[
        (
            "[Content_Types].xml",
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData></worksheet>"#,
        ),
        ("xl/sharedStrings.xml", sst.as_bytes()),
    ]);

    let mut limits = Limits::DEFAULT;
    limits.cell_text_bytes = 64;
    let err = XlsxSheets::with_limits(50, limits)
        .extract(&bytes, "xlsx")
        .expect_err("oversized <t> after </rPh> must be refused");
    assert!(matches!(err, ExtractError::TooLarge { .. }));
}

#[test]
fn custom_office_document_target_preflights_its_shared_strings() {
    // Regression: `_rels/.rels` pointing to `custom/workbook.xml` must preflight
    // `custom/sharedStrings.xml`, not only hardcoded `xl/sharedStrings.xml`.
    let mut bad_sst = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
    );
    bad_sst.push_str("<si><t>");
    for _ in 0..300 {
        bad_sst.push('Z');
    }
    bad_sst.push_str("</t></si></sst>");

    let bytes = zip_raw(&[
        (
            "[Content_Types].xml",
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="custom/workbook.xml"/></Relationships>"#,
        ),
        (
            "custom/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "custom/_rels/workbook.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "custom/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData></worksheet>"#,
        ),
        ("custom/sharedStrings.xml", bad_sst.as_bytes()),
        (
            "xl/sharedStrings.xml",
            br#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>ok</t></si></sst>"#,
        ),
    ]);

    let mut limits = Limits::DEFAULT;
    limits.cell_text_bytes = 64;
    let err = XlsxSheets::with_limits(50, limits)
        .extract(&bytes, "xlsx")
        .expect_err("oversized custom/sharedStrings.xml must be refused before calamine");
    assert!(matches!(err, ExtractError::TooLarge { .. }));
}

#[test]
fn shared_string_amplification_refused_before_allocating_rows() {
    // One 200-byte shared string referenced 20 times exceeds a 1024-byte output limit.
    let big = "A".repeat(200);
    let mut sheet = SheetSpec::worksheet("Amp").cell(1, 1, CellSpec::SharedString("H".to_owned()));
    for r in 2..=21 {
        sheet = sheet.cell(r, 1, CellSpec::SharedString(big.clone()));
    }
    let bytes = WorkbookBuilder::new().sheet(sheet).build();
    let mut limits = Limits::DEFAULT;
    limits.output_bytes = 1024;
    let err = XlsxSheets::with_limits(50, limits)
        .extract(&bytes, "xlsx")
        .expect_err("amplified shared strings must fail TooLarge");
    assert!(matches!(err, ExtractError::TooLarge { .. }));
}

#[test]
fn disallowed_part_at_entry_zero_does_not_break_valid_workbook() {
    // Putting `xl/vbaProject.bin` at ZIP entry 0 (offset 0) must still allow extraction
    // with zero semantic reads of `xl/vbaProject.bin`.
    let bytes = zip_raw(&[
        ("xl/vbaProject.bin", b"FAKE-VBA-PAYLOAD-AT-OFFSET-ZERO"),
        (
            "[Content_Types].xml",
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Col</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Val</t></is></c></row></sheetData></worksheet>"#,
        ),
    ]);

    let (res, log) = XlsxSheets::default().extract_observed(&bytes, "xlsm", &mut || {});
    let ext = res.expect("xlsm with vbaProject.bin at offset 0 must succeed");
    assert_eq!(ext.pages.len(), 1);
    assert!(log.disallowed_reads.is_empty());
    assert!(!log.entries_read.iter().any(|e| e == "xl/vbaProject.bin"));
}

#[test]
fn contiguous_disallowed_entry_after_allowed_eof_succeeds_with_zero_disallowed_reads() {
    // Placing `xl/vbaProject.bin` immediately after `xl/styles.xml` makes the EOF cursor
    // of `xl/styles.xml` equal `xl/vbaProject.bin`'s `header_start`. `calamine`'s
    // header-consistency validation calls `stream_position()` and restores that cursor
    // when opening subsequent allowed parts, which must neither fail nor log a disallowed read.
    let bytes = zip_raw(&[
        (
            "[Content_Types].xml",
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/styles.xml",
            br#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cellXfs count="1"><xf numFmtId="0"/></cellXfs></styleSheet>"#,
        ),
        ("xl/vbaProject.bin", b"FAKE-VBA-PAYLOAD-AFTER-STYLES"),
        (
            "xl/_rels/workbook.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Col</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Val</t></is></c></row></sheetData></worksheet>"#,
        ),
    ]);

    let (res, log) = XlsxSheets::default().extract_observed(&bytes, "xlsm", &mut || {});
    let ext = res.expect("contiguous disallowed part after styles.xml must not fail extraction");
    assert_eq!(ext.pages.len(), 1);
    assert_eq!(ext.pages[0].text, "Col\nVal\n");
    assert!(
        log.disallowed_reads.is_empty(),
        "unexpected disallowed reads: {:?}",
        log.disallowed_reads
    );
    assert!(!log.entries_read.iter().any(|e| e == "xl/vbaProject.bin"));
}

#[test]
fn sst_preflight_multibyte_utf8_in_cdata_and_comment_never_panics() {
    // 3-byte UTF-8 CJK characters inside comments and CDATA in `sharedStrings.xml`
    // must never trigger a UTF-8 char-boundary panic during streaming drain.
    let cjk_comment = "漢".repeat(3000);
    let cjk_cdata = "字".repeat(3000);
    let sst = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><!--{cjk_comment}--><si><t><![CDATA[{cjk_cdata}]]>ok</t></si></sst>"#
    );
    let bytes = zip_raw(&[
        (
            "[Content_Types].xml",
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData></worksheet>"#,
        ),
        ("xl/sharedStrings.xml", sst.as_bytes()),
    ]);

    let ext = XlsxSheets::default()
        .extract(&bytes, "xlsx")
        .expect("multibyte UTF-8 in comment/CDATA must succeed without panicking");
    assert_eq!(ext.pages.len(), 1);
}

fn corpus_mini_base_tree() -> Tree {
    let mut tree = Tree::new();
    tree.insert_bytes(
        "corpus/corpus.toml",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/corpus.toml"),
    );
    tree.insert_bytes(
        "corpus/ASSISTANT.md",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/ASSISTANT.md"),
    );
    tree.insert_bytes(
        "corpus/changes.md",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/changes.md"),
    );
    tree.insert_bytes(
        "corpus/registers/sources.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/sources.csv"),
    );
    tree.insert_bytes(
        "corpus/registers/claims.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/claims.csv"),
    );
    tree.insert_bytes(
        "corpus/registers/questions.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/questions.csv"),
    );
    tree.insert_bytes(
        "corpus/registers/conflicts.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/conflicts.csv"),
    );
    tree.insert_bytes(
        "corpus/registers/glossary.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/glossary.csv"),
    );
    tree
}

#[test]
fn cite_check_multibyte_percent_escape_and_csv_sheet_locator() {
    let mut tree = corpus_mini_base_tree();
    tree.insert_bytes(
        "corpus/sources/text/S-0001-v1/extraction.toml",
        b"tool = \"csv-rows\"\ntool_version = \"1\"\nmethod = \"csv-rows\"\nunit = \"window\"\nwindow_rows = 50\nrow_count = 3\nvalues = \"as-written\"\npage_count = 1\nthin_pages = []\noriginal_sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\n[pages]\np0001 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n",
    );
    tree.insert_bytes(
        "corpus/sources/text/S-0001-v1/p0001.txt",
        b"A\tB\n1\t2\n3\t4\n5\t6\n",
    );

    let today = CivilDate::parse("2026-06-01").expect("date");
    let host = Host::new(tree, today);
    let (model, _) = load(&host, &Options::default());
    let eff = EffectivePolicy::floor(false);
    let now = Now::new(today, 0).expect("now");
    let Decision::Allowed(allowed) =
        egress_check(&eff, &Dest::Handoff, None, None, now, Shipped::Never)
    else {
        panic!("handoff decision must be allowed");
    };
    let view = LabelledView::new(&model, &allowed, &ReadableStores::corpus());
    let facts = cite_facts(&view);
    let ev = ViewEvidence::new(&view);

    // 1. Multi-byte UTF-8 right after `%` must never panic.
    let multibyte = check_facts(
        &facts,
        &ev,
        "Malformed escape [@S-0001-v1, rec %a\u{00E9}!1].",
        None,
    );
    assert_eq!(multibyte.lines[0].verdict.status, CiteStatus::BrokenLocator);

    // 2. `sheet` locator on a `csv-rows` version (no named sheets) is Unchecked, not BrokenLocator.
    let csv_sheet = check_facts(
        &facts,
        &ev,
        "Sheet on CSV [@S-0001-v1, sheet Rates!A1].",
        None,
    );
    assert_ne!(csv_sheet.lines[0].verdict.status, CiteStatus::BrokenLocator);
}

#[test]
fn check_extraction_huge_sheet_last_does_not_hang() {
    // Regression: crafted `last = 4294967295` (even when `page_count` and `row_count`
    // also claim `4294967295` with `window_rows = 1`) must emit FB0212 immediately
    // without looping 4 billion times.
    let mut tree = corpus_mini_base_tree();
    tree.insert_bytes(
        "corpus/sources/text/S-0001-v1/extraction.toml",
        b"tool = \"xlsx-sheets\"\ntool_version = \"1\"\nmethod = \"xlsx-sheets\"\nunit = \"window\"\nwindow_rows = 1\nrow_count = 4294967295\nvalues = \"cached\"\npage_count = 4294967295\nthin_pages = []\noriginal_sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\n[pages]\np0001 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\n[sheets.Rates]\nfirst = 1\nlast = 4294967295\nrows = 4294967295\ncolumns = 1\n",
    );
    tree.insert_bytes("corpus/sources/text/S-0001-v1/p0001.txt", b"H\nV\n");

    let today = CivilDate::parse("2026-06-01").expect("date");
    let host = Host::new(tree, today);
    let (model, mut full_report) = load(&host, &Options::default());
    fieldbook_core::check::extraction::check(&model, &Options::default(), &mut full_report);
    assert!(
        full_report
            .diagnostics
            .iter()
            .any(|d| d.code == fieldbook_core::check::Code::Fb0212),
        "expected FB0212 for huge sheet.last and page_count"
    );
}
