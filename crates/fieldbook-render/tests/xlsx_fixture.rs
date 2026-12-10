//! Deterministic `rust_xlsxwriter` fixture builder and byte-identity check for `xlsx-sheets@1`.

#![expect(
    clippy::expect_used,
    reason = "test-only fixture builder panics on unexpected rust_xlsxwriter error"
)]

use rust_xlsxwriter::{DocProperties, ExcelDateTime, Format, Formula, Workbook};

fn fixed_properties() -> DocProperties {
    let dt = ExcelDateTime::from_ymd(2026, 1, 1).expect("valid fixed creation date");
    DocProperties::new().set_creation_datetime(&dt)
}

/// Builds `tests/fixtures/extract/xlsx-sheets/original.xlsx` deterministically.
fn build_extract_fixture() -> Vec<u8> {
    let mut wb = Workbook::new();
    wb.set_properties(&fixed_properties());

    let date_fmt = Format::new().set_num_format("yyyy-mm-dd");

    // 1. Sheet `Rates`: header + 120 synthetic rows of 6 columns.
    let rates = wb.add_worksheet();
    rates.set_name("Rates").expect("Rates name");
    let headers = ["Item", "Unit", "Rate", "Effective", "Extended", "Notes"];
    for (col, h) in headers.iter().enumerate() {
        let col_u16 = u16::try_from(col).expect("column index fits u16");
        rates.write_string(0, col_u16, *h).expect("write header");
    }

    for i in 1u32..=120 {
        let r = i;
        rates
            .write_string(r, 0, format!("ITEM-{i:03}"))
            .expect("write item");
        rates.write_string(r, 1, "HR").expect("write unit");
        let rate_val = if i == 1 {
            41.2_f64
        } else {
            10.0 + f64::from(i) * 0.5
        };
        rates.write_number(r, 2, rate_val).expect("write rate");

        // Date cell: 2023-07-16 on row 1 (serial 45123), and subsequent days.
        let dt =
            ExcelDateTime::from_serial_datetime(45123.0 + f64::from(i - 1)).expect("valid date");
        rates
            .write_datetime_with_format(r, 3, &dt, &date_fmt)
            .expect("write date");

        // Formula column with cached result.
        let excel_row = i + 1;
        let extended = rate_val * 10.0;
        let result_str = if extended.fract().abs() < 1e-9 {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "synthetic extended values are small whole numbers"
            )]
            let whole = extended as i64;
            format!("{whole}")
        } else {
            format!("{extended}")
        };
        let formula = Formula::new(format!("=C{excel_row}*10")).set_result(result_str);
        rates.write_formula(r, 4, formula).expect("write formula");

        let note = if i == 1 {
            "First\trow\nwith break".to_owned()
        } else {
            format!("Synthetic note {i}")
        };
        rates.write_string(r, 5, note).expect("write note");
    }

    // 2. Sheet `Notes`, hidden, header + 3 rows.
    let notes = wb.add_worksheet();
    notes.set_name("Notes").expect("Notes name");
    notes.set_hidden(true);
    notes.write_string(0, 0, "Key").expect("Notes header 0");
    notes.write_string(0, 1, "Value").expect("Notes header 1");
    for i in 1u32..=3 {
        notes
            .write_string(i, 0, format!("N-{i}"))
            .expect("Notes key");
        notes
            .write_string(i, 1, format!("Hidden note {i}"))
            .expect("Notes value");
    }

    // 3. Sheet `Blank`, with no cell.
    let blank = wb.add_worksheet();
    blank.set_name("Blank").expect("Blank name");

    wb.save_to_buffer().expect("save extract fixture")
}

/// Builds `tests/fixtures/ports/extractor/xlsx-sheets@1/input.xlsx` deterministically.
fn build_port_fixture() -> Vec<u8> {
    let mut wb = Workbook::new();
    wb.set_properties(&fixed_properties());

    let sheet = wb.add_worksheet();
    sheet.set_name("Sheet1").expect("Sheet1 name");
    sheet.write_string(0, 0, "Code").expect("h0");
    sheet.write_string(0, 1, "Rate").expect("h1");
    sheet.write_string(1, 0, "A1").expect("r1c0");
    sheet.write_number(1, 1, 41.2).expect("r1c1");
    sheet.write_string(2, 0, "A2").expect("r2c0");
    sheet.write_number(2, 1, 55.0).expect("r2c1");

    wb.save_to_buffer().expect("save port fixture")
}

fn unzip_entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    use std::io::{Cursor, Read};

    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("open xlsx zip");
    let mut entries = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).expect("zip entry");
        let name = entry.name().expect("zip entry name").into_owned();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).expect("read zip entry");
        entries.push((name, data));
    }
    entries
}

#[test]
fn xlsx_fixtures_match_the_writer() {
    let expected_extract = build_extract_fixture();
    let actual_extract: &[u8] =
        include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/original.xlsx");
    assert_eq!(
        unzip_entries(actual_extract),
        unzip_entries(&expected_extract),
        "tests/fixtures/extract/xlsx-sheets/original.xlsx entries drifted from deterministic writer"
    );
    #[cfg(unix)]
    assert_eq!(
        actual_extract,
        expected_extract.as_slice(),
        "tests/fixtures/extract/xlsx-sheets/original.xlsx raw bytes drifted from deterministic writer"
    );

    let expected_port = build_port_fixture();
    let actual_port: &[u8] =
        include_bytes!("../../../tests/fixtures/ports/extractor/xlsx-sheets@1/input.xlsx");
    assert_eq!(
        unzip_entries(actual_port),
        unzip_entries(&expected_port),
        "tests/fixtures/ports/extractor/xlsx-sheets@1/input.xlsx entries drifted from deterministic writer"
    );
    #[cfg(unix)]
    assert_eq!(
        actual_port,
        expected_port.as_slice(),
        "tests/fixtures/ports/extractor/xlsx-sheets@1/input.xlsx raw bytes drifted from deterministic writer"
    );
}
