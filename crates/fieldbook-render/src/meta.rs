//! Re-exports of shared core build and edition metadata (`fieldbook_core::edition`).

pub use fieldbook_core::edition::{
    BuildInfo, BuildProfile, DEFAULT_WORKBOOK_EPOCH, EditionInfo, MetadataError, RenderContext,
};

/// A count with a comma between thousands (`28,857`), the way the build banner prints it.
#[must_use]
pub(crate) fn format_comma_separated(n: usize) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let len = bytes.len();
    if len <= 3 {
        return s;
    }
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(char::from(b));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_comma_separated_formats_numbers() {
        assert_eq!(format_comma_separated(0), "0");
        assert_eq!(format_comma_separated(999), "999");
        assert_eq!(format_comma_separated(1_000), "1,000");
        assert_eq!(format_comma_separated(28_857), "28,857");
        assert_eq!(format_comma_separated(1_000_000), "1,000,000");
    }
}
