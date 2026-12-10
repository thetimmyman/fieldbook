//! Cell value formatting and Excel serial date conversion for `xlsx-sheets@1`.
//!
//! **Rules.** Pure: no I/O, no date crate. Writes stored values only (never formulas,
//! never display number formats).

use calamine::DataRef;

/// Formats a single [`calamine::DataRef`] cell value as its canonical stored text.
#[must_use]
pub fn cell_text(cell: &DataRef<'_>, is_1904: bool) -> String {
    match cell {
        DataRef::Empty => String::new(),
        DataRef::String(s) | DataRef::DateTimeIso(s) | DataRef::DurationIso(s) => clean_text(s),
        DataRef::SharedString(s) => clean_text(s),
        DataRef::Int(i) => i.to_string(),
        DataRef::Float(f) => format_float(*f),
        DataRef::Bool(true) => "TRUE".to_owned(),
        DataRef::Bool(false) => "FALSE".to_owned(),
        DataRef::Error(e) => e.to_string(),
        DataRef::DateTime(dt) => {
            if dt.is_duration() {
                format_float(dt.as_f64())
            } else {
                date_text(dt.as_f64(), is_1904).unwrap_or_else(|| format_float(dt.as_f64()))
            }
        }
    }
}

/// Replaces each tab, CRLF, CR, or LF with a single ASCII space.
pub(crate) fn clean_text(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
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

/// Formats a stored IEEE-754 float:
/// - non-finite -> `#NUM!`
/// - `-0.0` or `0.0` -> `0`
/// - finite whole number with `|f| < 1e15` -> decimal integer with no `.0`
/// - any other finite float -> Rust `Display` (shortest decimal, never an exponent)
fn format_float(f: f64) -> String {
    if !f.is_finite() {
        return "#NUM!".to_owned();
    }
    if f == 0.0 {
        return "0".to_owned();
    }
    if f.fract() == 0.0 && f.abs() < 1e15 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "f is finite, whole, and |f| < 1e15 < i64::MAX"
        )]
        let i = f as i64;
        return i.to_string();
    }
    format!("{f}")
}

/// Unix-epoch day offset for `1899-12-31` (`-25_568`).
const DAYS_1899_12_31: i64 = -25_568;
/// Unix-epoch day offset for `1899-12-30` (`-25_569`).
const DAYS_1899_12_30: i64 = -25_569;
/// Unix-epoch day offset for `1904-01-01` (`-24_107`).
const DAYS_1904_01_01: i64 = -24_107;
/// Maximum supported civil year (9999-12-31).
const MAX_YEAR: i64 = 9_999;

/// Converts an Excel date/time serial number to ISO 8601 text.
///
/// - Serial `< 1` (and not carrying into day 1): `HH:MM:SS`
/// - 1900 system: `1..=59` -> `1899-12-31 + serial`, `60` -> `"1900-02-29"`,
///   `>= 61` -> `1899-12-30 + serial`
/// - 1904 system: `1904-01-01 + serial`
/// - Midnight omits the time part (`YYYY-MM-DD`); non-midnight uses `YYYY-MM-DDTHH:MM:SS`.
/// - Negative, non-finite, or post-`9999-12-31` serials return `None`.
#[must_use]
pub fn date_text(serial: f64, is_1904: bool) -> Option<String> {
    if !serial.is_finite() || serial < 0.0 {
        return None;
    }

    let day_floor = serial.floor();
    if day_floor > 4_000_000.0 {
        return None;
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "day_floor is finite and in 0..=4_000_000"
    )]
    let mut days = day_floor as i64;
    let frac = serial - day_floor;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "frac is in [0.0, 1.0), so frac * 86400 rounds to 0..=86400"
    )]
    let mut secs = (frac * 86_400.0).round() as i64;
    if secs >= 86_400 {
        secs -= 86_400;
        days += 1;
    }

    let hh = secs / 3600;
    let mm = (secs % 3600) / 60;
    let ss = secs % 60;

    if days == 0 {
        return Some(format!("{hh:02}:{mm:02}:{ss:02}"));
    }

    let (year, month, day) = if is_1904 {
        civil_from_days(DAYS_1904_01_01 + days)
    } else if days == 60 {
        (1900, 2, 29)
    } else if days < 60 {
        civil_from_days(DAYS_1899_12_31 + days)
    } else {
        civil_from_days(DAYS_1899_12_30 + days)
    };

    if !(1..=MAX_YEAR).contains(&year) {
        return None;
    }

    if secs == 0 {
        Some(format!("{year:04}-{month:02}-{day:02}"))
    } else {
        Some(format!(
            "{year:04}-{month:02}-{day:02}T{hh:02}:{mm:02}:{ss:02}"
        ))
    }
}

/// Converts days since `1970-01-01` to proleptic Gregorian `(year, month, day)`.
///
/// Howard Hinnant's `civil_from_days` algorithm (public domain), no date crate.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097).cast_unsigned(); // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe.cast_signed() + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + i64::from(m <= 2);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "m is 1..=12 and d is 1..=31"
    )]
    (year, m as u32, d as u32)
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
    use calamine::{CellErrorType, ExcelDateTime, ExcelDateTimeType};

    #[test]
    fn a_string_is_written_as_stored() {
        assert_eq!(
            cell_text(&DataRef::String("Alpha 42".to_owned()), false),
            "Alpha 42"
        );
        assert_eq!(cell_text(&DataRef::SharedString("Beta"), false), "Beta");
    }

    #[test]
    fn tab_cr_lf_and_crlf_in_a_cell_become_one_space() {
        assert_eq!(
            cell_text(&DataRef::String("a\tb\rc\nd\r\ne".to_owned()), false),
            "a b c d e"
        );
    }

    #[test]
    fn an_empty_string_is_an_empty_cell() {
        assert_eq!(cell_text(&DataRef::String(String::new()), false), "");
        assert_eq!(cell_text(&DataRef::SharedString(""), false), "");
        assert_eq!(cell_text(&DataRef::Empty, false), "");
    }

    #[test]
    fn a_stored_41_2_is_written_41_2() {
        assert_eq!(cell_text(&DataRef::Float(41.2), false), "41.2");
    }

    #[test]
    fn a_whole_float_has_no_decimal_point() {
        assert_eq!(cell_text(&DataRef::Float(42.0), false), "42");
        assert_eq!(cell_text(&DataRef::Float(-12345.0), false), "-12345");
    }

    #[test]
    fn negative_zero_is_zero() {
        assert_eq!(cell_text(&DataRef::Float(-0.0), false), "0");
    }

    #[test]
    fn a_large_float_has_no_exponent() {
        let s = cell_text(&DataRef::Float(1e20), false);
        assert!(!s.contains('e') && !s.contains('E'), "got {s}");
        assert_eq!(s, "100000000000000000000");
    }

    #[test]
    fn a_float_that_is_not_finite_is_num() {
        assert_eq!(cell_text(&DataRef::Float(f64::NAN), false), "#NUM!");
        assert_eq!(cell_text(&DataRef::Float(f64::INFINITY), false), "#NUM!");
        assert_eq!(
            cell_text(&DataRef::Float(f64::NEG_INFINITY), false),
            "#NUM!"
        );
    }

    #[test]
    fn booleans_are_upper_case() {
        assert_eq!(cell_text(&DataRef::Bool(true), false), "TRUE");
        assert_eq!(cell_text(&DataRef::Bool(false), false), "FALSE");
    }

    #[test]
    fn every_error_has_its_excel_text() {
        let cases = [
            (CellErrorType::Div0, "#DIV/0!"),
            (CellErrorType::NA, "#N/A"),
            (CellErrorType::Name, "#NAME?"),
            (CellErrorType::Null, "#NULL!"),
            (CellErrorType::Num, "#NUM!"),
            (CellErrorType::Ref, "#REF!"),
            (CellErrorType::Value, "#VALUE!"),
            (CellErrorType::GettingData, "#DATA!"),
        ];
        for (err, expected) in cases {
            assert_eq!(cell_text(&DataRef::Error(err), false), expected);
        }
    }

    #[test]
    fn serial_45123_is_2023_07_16() {
        assert_eq!(date_text(45123.0, false).as_deref(), Some("2023-07-16"));
    }

    #[test]
    fn serial_61_is_1900_03_01() {
        assert_eq!(date_text(61.0, false).as_deref(), Some("1900-03-01"));
    }

    #[test]
    fn serial_60_is_the_fictional_1900_02_29() {
        assert_eq!(date_text(60.0, false).as_deref(), Some("1900-02-29"));
    }

    #[test]
    fn serial_59_is_1900_02_28() {
        assert_eq!(date_text(59.0, false).as_deref(), Some("1900-02-28"));
    }

    #[test]
    fn a_serial_below_1_is_a_time() {
        assert_eq!(date_text(0.5, false).as_deref(), Some("12:00:00"));
        assert_eq!(date_text(0.25, false).as_deref(), Some("06:00:00"));
    }

    #[test]
    fn a_1904_serial_adds_the_1904_epoch() {
        // 1904-01-01 + 1 = 1904-01-02; 1904-01-01 + 43661 = 2023-07-16.
        assert_eq!(date_text(1.0, true).as_deref(), Some("1904-01-02"));
        assert_eq!(date_text(43661.0, true).as_deref(), Some("2023-07-16"));
    }

    #[test]
    fn the_time_part_rounds_to_a_second_and_carries() {
        // 45123 + 86399.6/86400 rounds to 86400s -> carries into 2023-07-17 midnight.
        let serial = 45123.0 + (86_399.6 / 86_400.0);
        assert_eq!(date_text(serial, false).as_deref(), Some("2023-07-17"));
        // Non-midnight time rounds cleanly.
        let serial2 = 45123.0 + (3661.4 / 86_400.0);
        assert_eq!(
            date_text(serial2, false).as_deref(),
            Some("2023-07-16T01:01:01")
        );
    }

    #[test]
    fn midnight_has_no_time_part() {
        assert_eq!(date_text(45123.0, false).as_deref(), Some("2023-07-16"));
    }

    #[test]
    fn a_negative_serial_is_a_number() {
        assert_eq!(date_text(-5.0, false), None);
        let dt = ExcelDateTime::new(-5.0, ExcelDateTimeType::DateTime, false);
        assert_eq!(cell_text(&DataRef::DateTime(dt), false), "-5");
    }

    #[test]
    fn a_duration_is_the_number_stored() {
        let dur = ExcelDateTime::new(1.5, ExcelDateTimeType::TimeDelta, false);
        assert_eq!(cell_text(&DataRef::DateTime(dur), false), "1.5");
    }

    #[test]
    fn date_text_never_panics_on_random_serials() {
        let mut r = rng::Rng::new(1);
        for _ in 0..200 {
            let bits = r.next_u64();
            let f = f64::from_bits(bits);
            let _ = date_text(f, false);
            let _ = date_text(f, true);
        }
    }
}
