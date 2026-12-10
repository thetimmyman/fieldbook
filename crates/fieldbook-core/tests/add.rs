//! Tests for `fieldbook-core::add` workbook file-type handling (`extract-xlsx-sheets`).

use fieldbook_core::add::{TEXT_TYPES, needs_extraction};

#[test]
fn the_four_workbook_types_need_no_extraction_flag() {
    for ext in ["xlsx", "xlsm", "xls", "xlsb"] {
        assert!(TEXT_TYPES.contains(&ext), "{ext} must be in TEXT_TYPES");
        let lower = format!("rates.{ext}");
        let upper = format!("RATES.{}", ext.to_ascii_uppercase());
        assert!(
            !needs_extraction(&lower),
            "needs_extraction({lower}) must be false"
        );
        assert!(
            !needs_extraction(&upper),
            "needs_extraction({upper}) must be false"
        );
    }
}

#[test]
fn ods_still_needs_extraction() {
    assert!(needs_extraction("rates.ods"));
    assert!(needs_extraction("template.xltx"));
    assert!(needs_extraction("template.xltm"));
}
