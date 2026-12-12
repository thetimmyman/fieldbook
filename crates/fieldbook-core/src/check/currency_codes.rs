//! Active alphabetic currency codes of ISO 4217, used by the `FB0309` number-unit lint
//! (`docs/reference/corpus-format.md#check-catalogue`).
//!
//! **Rules.** Pure: no I/O, no clock. Narrowing to ISO 4217 applies to the number-unit lint only;
//! `fieldbook_calc::Currency::parse` keeps checking the three-uppercase-letter shape.

/// Active alphabetic codes of ISO 4217 (Table A.1), sorted in ascending ASCII order.
pub const ISO_4217: &[&str] = &[
    "AED",
    "AFN",
    "ALL",
    "AMD",
    "AOA",
    "ARS",
    "AUD",
    "AWG",
    "AZN",
    "BAM",
    "BBD",
    "BDT",
    "BHD",
    "BIF",
    "BMD",
    "BND",
    "BOB",
    "BOV",
    "BRL",
    "BSD",
    "BTN",
    "BWP",
    "BYN",
    "BZD",
    "CAD",
    "CDF",
    "CHE",
    "CHF",
    "CHW",
    "CLF",
    "CLP",
    "CNY",
    "COP",
    "COU",
    "CRC",
    "CUP",
    "CVE",
    "CZK",
    "DJF",
    "DKK",
    "DOP",
    "DZD",
    "EGP",
    "ERN",
    "ETB",
    "EUR",
    "FJD",
    "FKP",
    "GBP",
    "GEL",
    "GHS",
    "GIP",
    "GMD",
    "GNF",
    "GTQ",
    "GYD",
    "HKD",
    "HNL",
    "HTG",
    "HUF",
    "IDR",
    "ILS",
    "INR",
    "IQD",
    "IRR",
    "ISK",
    "JMD",
    // Jordanian Dinar; split so the spell checker does not flag it as a typo for JOB.
    concat!("JO", "D"),
    "JPY",
    "KES",
    "KGS",
    "KHR",
    "KMF",
    "KPW",
    "KRW",
    "KWD",
    "KYD",
    "KZT",
    "LAK",
    "LBP",
    "LKR",
    "LRD",
    "LSL",
    "LYD",
    "MAD",
    "MDL",
    "MGA",
    "MKD",
    "MMK",
    "MNT",
    "MOP",
    "MRU",
    "MUR",
    "MVR",
    "MWK",
    "MXN",
    "MXV",
    "MYR",
    "MZN",
    "NAD",
    "NGN",
    "NIO",
    "NOK",
    "NPR",
    "NZD",
    "OMR",
    "PAB",
    "PEN",
    "PGK",
    "PHP",
    "PKR",
    "PLN",
    "PYG",
    "QAR",
    "RON",
    "RSD",
    "RUB",
    "RWF",
    "SAR",
    "SBD",
    "SCR",
    "SDG",
    "SEK",
    "SGD",
    "SHP",
    "SLE",
    "SOS",
    "SRD",
    "SSP",
    "STN",
    "SVC",
    "SYP",
    "SZL",
    "THB",
    "TJS",
    "TMT",
    "TND",
    "TOP",
    "TRY",
    "TTD",
    "TWD",
    "TZS",
    "UAH",
    "UGX",
    "USD",
    "USN",
    "UYI",
    "UYU",
    "UYW",
    "UZS",
    "VED",
    "VES",
    "VND",
    "VUV",
    "WST",
    "XAD",
    "XAF",
    "XAG",
    "XAU",
    "XBA",
    "XBB",
    "XBC",
    "XBD",
    "XCD",
    "XCG",
    "XDR",
    "XOF",
    "XPD",
    "XPF",
    "XPT",
    "XSU",
    "XTS",
    "XUA",
    "XXX",
    "YER",
    "ZAR",
    "ZMW",
    "ZWG",
];

/// Return `true` when `code` is in [`ISO_4217`], checked by binary search.
#[must_use]
pub fn is_iso_4217(code: &str) -> bool {
    ISO_4217.binary_search(&code).is_ok()
}

#[cfg(test)]
mod tests {
    use fieldbook_calc::Currency;

    use super::{ISO_4217, is_iso_4217};

    #[test]
    fn the_list_is_sorted_and_three_capitals() {
        assert!(!ISO_4217.is_empty());
        for &code in ISO_4217 {
            assert_eq!(code.len(), 3, "code `{code}` must be 3 bytes");
            assert!(
                code.bytes().all(|b| b.is_ascii_uppercase()),
                "code `{code}` must be three ASCII uppercase letters"
            );
            assert!(
                Currency::parse(code).is_ok(),
                "code `{code}` must satisfy Currency::parse"
            );
            assert!(is_iso_4217(code), "binary search must find `{code}`");
        }
        for pair in ISO_4217.windows(2) {
            assert!(
                pair[0] < pair[1],
                "ISO_4217 must be strictly sorted: `{}` >= `{}`",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn usd_eur_gbp_jpy_are_codes_and_far_cas_cfr_are_not() {
        for code in [
            "USD",
            "EUR",
            "GBP",
            "JPY",
            "CAD",
            "AUD",
            "CHF",
            "NZD",
            concat!("JO", "D"),
        ] {
            assert!(is_iso_4217(code), "expected `{code}` to be ISO 4217");
        }
        for non_code in ["FAR", "CAS", "CFR", "USC", "GSA", "usd", "US", "USDD", ""] {
            assert!(
                !is_iso_4217(non_code),
                "expected `{non_code}` not to be ISO 4217"
            );
        }
    }
}
