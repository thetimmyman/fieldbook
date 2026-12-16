//! Pure quote matching, text normalisation, and locator resolution.
//!
//! **Responsibility.** Pure quote search across extracted pages ([`find`]), offset-preserving
//! text normalisation ([`normalise`]), and locator-to-page-range resolution ([`locator_resolves`]).
//! Each line-end hyphen is tried independently (kept with break as space, kept and joined,
//! removed and joined, in that order) and the leftmost match on the first page in range is returned.
//!
//! **Rules.** Pure: no I/O, clock, environment, or process access. Never panics on arbitrary
//! Unicode inputs.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use unicode_normalization::UnicodeNormalization;

use crate::check::Code;
use crate::extraction::ExtractionToml;
use crate::ids::VersionId;
use crate::schema::locator::Locator;

/// Single-quote code points folded to ASCII single quote `'`.
const SINGLE_QUOTES: &[char] = &[
    '\u{2018}', // Left single quotation mark
    '\u{2019}', // Right single quotation mark
    '\u{201A}', // Single low-9 quotation mark
    '\u{201B}', // Single high-reversed-9 quotation mark
    '\u{2032}', // Prime
];

/// Double-quote code points folded to ASCII double quote `"`.
const DOUBLE_QUOTES: &[char] = &[
    '\u{201C}', // Left double quotation mark
    '\u{201D}', // Right double quotation mark
    '\u{201E}', // Double low-9 quotation mark
    '\u{201F}', // Double high-reversed-9 quotation mark
    '\u{2033}', // Double prime
];

/// Dash and minus code points folded to ASCII hyphen-minus `-`.
const DASHES: &[char] = &[
    '\u{058A}', // Armenian hyphen
    '\u{05BE}', // Hebrew punctuation maqaf
    '\u{1400}', // Canadian syllabics hyphen
    '\u{1806}', // Mongolian todo soft hyphen
    '\u{2010}', // Hyphen
    '\u{2011}', // Non-breaking hyphen
    '\u{2012}', // Figure dash
    '\u{2013}', // En dash
    '\u{2014}', // Em dash
    '\u{2015}', // Horizontal bar
    '\u{2212}', // Minus sign
    '\u{2E17}', // Double oblique hyphen
    '\u{2E1A}', // Hyphen with diaeresis
    '\u{2E3A}', // Two-em dash
    '\u{2E3B}', // Three-em dash
    '\u{2E40}', // Double hyphen
    '\u{2E5D}', // Oblique hyphen
    '\u{FE31}', // Presentation form for vertical em dash
    '\u{FE32}', // Presentation form for vertical en dash
    '\u{FE58}', // Small em dash
    '\u{FE63}', // Small hyphen-minus
    '\u{FF0D}', // Fullwidth hyphen-minus
];

fn is_single_quote(c: char) -> bool {
    c == '\'' || SINGLE_QUOTES.contains(&c)
}

fn is_double_quote(c: char) -> bool {
    c == '"' || DOUBLE_QUOTES.contains(&c)
}

fn is_dash(c: char) -> bool {
    c == '-' || DASHES.contains(&c)
}

fn fold_char(c: char) -> char {
    if is_single_quote(c) {
        '\''
    } else if is_double_quote(c) {
        '"'
    } else if is_dash(c) {
        '-'
    } else {
        c
    }
}

/// Where a quote was found: the absolute page number (from 1) and the byte range of the match in that page's ORIGINAL text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Absolute 1-based page number where the quote was matched.
    pub page: u32,
    /// Byte offset in the original page text where the match begins.
    pub start: usize,
    /// Byte offset in the original page text where the match ends.
    pub end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LineEndHyphen {
    hyphen_start: usize,
    hyphen_end: usize,
    break_end: usize,
}

fn find_line_end_hyphens(text: &str) -> Vec<LineEndHyphen> {
    let mut hyphens = Vec::new();
    let mut prev_char: Option<char> = None;

    for (h_start, ch) in text.char_indices() {
        let is_prev_alphanumeric = prev_char.is_some_and(char::is_alphanumeric);
        prev_char = Some(ch);

        if !is_prev_alphanumeric || !is_dash(ch) {
            continue;
        }

        let h_end = h_start.saturating_add(ch.len_utf8());
        let Some(after_hyphen) = text.get(h_end..) else {
            continue;
        };

        // Optional spaces/tabs before line break
        let spaces_len = after_hyphen
            .chars()
            .take_while(|&c| c == ' ' || c == '\t')
            .map(char::len_utf8)
            .sum::<usize>();

        let Some(at_break) = after_hyphen.get(spaces_len..) else {
            continue;
        };

        let break_len = if at_break.starts_with("\r\n") {
            2
        } else if at_break.starts_with('\n') || at_break.starts_with('\r') {
            1
        } else {
            continue;
        };

        let Some(after_break) = at_break.get(break_len..) else {
            continue;
        };

        // Optional whitespace (indentation)
        let indent_len = after_break
            .chars()
            .take_while(|&c| c.is_whitespace() && c != '\n' && c != '\r')
            .map(char::len_utf8)
            .sum::<usize>();

        let Some(after_indent) = after_break.get(indent_len..) else {
            continue;
        };

        // Must be followed by a non-whitespace char
        let Some(next_ch) = after_indent.chars().next() else {
            continue;
        };
        if next_ch.is_whitespace() {
            continue;
        }

        let break_end = h_end
            .saturating_add(spaces_len)
            .saturating_add(break_len)
            .saturating_add(indent_len);

        hyphens.push(LineEndHyphen {
            hyphen_start: h_start,
            hyphen_end: h_end,
            break_end,
        });
    }

    hyphens
}

struct NormalisedOutput {
    text: String,
    ranges: Vec<(usize, usize)>,
}

struct WhitespaceState {
    out: NormalisedOutput,
    pending_ws: Option<(usize, usize)>,
    has_emitted_non_ws: bool,
}

impl WhitespaceState {
    fn feed(&mut self, ch: char, orig_start: usize, orig_end: usize) {
        if ch.is_whitespace() {
            match &mut self.pending_ws {
                Some((_, end)) => {
                    *end = orig_end;
                }
                None => {
                    self.pending_ws = Some((orig_start, orig_end));
                }
            }
        } else {
            if self.has_emitted_non_ws {
                if let Some((ws_start, ws_end)) = self.pending_ws.take() {
                    self.out.text.push(' ');
                    self.out.ranges.push((ws_start, ws_end));
                }
            } else {
                self.pending_ws = None;
                self.has_emitted_non_ws = true;
            }
            let ch_len = ch.len_utf8();
            self.out.text.push(ch);
            for _ in 0..ch_len {
                self.out.ranges.push((orig_start, orig_end));
            }
        }
    }
}

fn process_chunk(chunk_str: &str, orig_start: usize, orig_end: usize, state: &mut WhitespaceState) {
    for ch in chunk_str.nfkc() {
        let folded = fold_char(ch);
        state.feed(folded, orig_start, orig_end);
    }
}

/// A chunk may start before `c` only when nothing earlier can compose or reorder with it:
/// the first character of its compatibility decomposition is a starter that never
/// combines backward (every ASCII character is one).
fn starts_chunk(c: char) -> bool {
    if c.is_ascii() {
        return true;
    }
    let mut first = None;
    unicode_normalization::char::decompose_compatible(c, |d| {
        if first.is_none() {
            first = Some(d);
        }
    });
    let lead = first.unwrap_or(c);
    unicode_normalization::char::canonical_combining_class(lead) == 0
        && unicode_normalization::is_nfkc_quick(std::iter::once(lead))
            == unicode_normalization::IsNormalized::Yes
}

fn process_segment(s: &str, base_offset: usize, state: &mut WhitespaceState) {
    let mut chunk_start: Option<usize> = None;
    for (i, c) in s.char_indices() {
        if starts_chunk(c) {
            if let Some(start) = chunk_start
                && let Some(chunk_str) = s.get(start..i)
            {
                process_chunk(
                    chunk_str,
                    base_offset.saturating_add(start),
                    base_offset.saturating_add(i),
                    state,
                );
            }
            chunk_start = Some(i);
        } else if chunk_start.is_none() {
            chunk_start = Some(i);
        }
    }
    if let Some(start) = chunk_start
        && let Some(chunk_str) = s.get(start..)
    {
        process_chunk(
            chunk_str,
            base_offset.saturating_add(start),
            base_offset.saturating_add(s.len()),
            state,
        );
    }
}

fn normalise_with_offsets(text: &str) -> (String, Vec<(usize, usize)>) {
    let mut state = WhitespaceState {
        out: NormalisedOutput {
            text: String::with_capacity(text.len()),
            ranges: Vec::with_capacity(text.len()),
        },
        pending_ws: None,
        has_emitted_non_ws: false,
    };

    process_segment(text, 0, &mut state);

    (state.out.text, state.out.ranges)
}

fn page_sites(text: &str, norm: &str, ranges: &[(usize, usize)]) -> Vec<usize> {
    let mut sites = Vec::new();
    let norm_bytes = norm.as_bytes();
    for h in find_line_end_hyphens(text) {
        let ni = ranges.partition_point(|r| r.0 < h.hyphen_start);
        if ranges.get(ni).map(|r| r.0) == Some(h.hyphen_start)
            && norm_bytes.get(ni) == Some(&b'-')
            && norm_bytes.get(ni.saturating_add(1)) == Some(&b' ')
        {
            sites.push(ni);
        }
    }
    sites.sort_unstable();
    sites.dedup();
    sites
}

fn walk(
    norm: &[u8],
    sites: &[usize],
    quote: &[u8],
    mut i: usize,
    mut q: usize,
    mut last: Option<usize>,
) -> Option<usize> {
    loop {
        if q == quote.len() {
            return last;
        }
        let &nb = norm.get(i)?;
        if sites.binary_search(&i).is_ok() {
            if quote.get(q) == Some(&b'-') {
                if let Some(res) = walk(
                    norm,
                    sites,
                    quote,
                    i.saturating_add(1),
                    q.saturating_add(1),
                    Some(i),
                ) {
                    return Some(res);
                }
                if let Some(res) = walk(
                    norm,
                    sites,
                    quote,
                    i.saturating_add(2),
                    q.saturating_add(1),
                    Some(i),
                ) {
                    return Some(res);
                }
            }
            if q > 0
                && let Some(res) = walk(norm, sites, quote, i.saturating_add(2), q, last)
            {
                return Some(res);
            }
            return None;
        }
        if Some(&nb) == quote.get(q) {
            let i_old = i;
            i = i.saturating_add(1);
            q = q.saturating_add(1);
            last = Some(i_old);
            continue;
        }
        return None;
    }
}

/// Pre-normalised extracted page text ready for repeated quote searches.
///
/// Constructing a [`PreparedPage`] once per extracted page avoids repeating Unicode NFKC
/// normalisation and line-end-hyphen scanning across many claims while producing spans
/// identical to [`find`].
#[derive(Debug, Clone)]
pub struct PreparedPage {
    norm: String,
    ranges: Vec<(usize, usize)>,
    sites: Vec<usize>,
}

impl PreparedPage {
    /// Normalises `page_text` and locates its line-end hyphenation sites.
    #[must_use]
    pub fn new(page_text: &str) -> Self {
        let (norm, ranges) = normalise_with_offsets(page_text);
        let sites = page_sites(page_text, &norm, &ranges);
        Self {
            norm,
            ranges,
            sites,
        }
    }

    /// Searches this prepared page for an already-normalised quote (`norm_quote`) and validates
    /// the matched byte offsets against the original `page_text`.
    #[must_use]
    pub fn find_normalised(
        &self,
        page_text: &str,
        norm_quote: &str,
        page_num: u32,
    ) -> Option<Span> {
        if norm_quote.is_empty() {
            return None;
        }
        let (start_idx, last_idx) = if self.sites.is_empty() {
            let start = self.norm.find(norm_quote)?;
            let last = start.checked_add(norm_quote.len())?.checked_sub(1)?;
            (start, last)
        } else {
            let first_byte = norm_quote.as_bytes().first()?;
            let norm_bytes = self.norm.as_bytes();
            let quote_bytes = norm_quote.as_bytes();
            let mut hit = None;
            for (i, &b) in norm_bytes.iter().enumerate() {
                if b == *first_byte
                    && let Some(last) = walk(norm_bytes, &self.sites, quote_bytes, i, 0, None)
                {
                    hit = Some((i, last));
                    break;
                }
            }
            hit?
        };
        let &(start, _) = self.ranges.get(start_idx)?;
        let &(_, end) = self.ranges.get(last_idx)?;
        if start > end || !page_text.is_char_boundary(start) || !page_text.is_char_boundary(end) {
            return None;
        }
        Some(Span {
            page: page_num,
            start,
            end,
        })
    }

    /// Searches this prepared page for `quote`, returning the leftmost matching [`Span`].
    #[must_use]
    pub fn find(&self, page_text: &str, quote: &str, page_num: u32) -> Option<Span> {
        let norm_quote = normalise(quote);
        self.find_normalised(page_text, &norm_quote, page_num)
    }
}

/// Deterministic cache of [`PreparedPage`]s keyed by `(VersionId, 1-based page number)`.
///
/// Scoped to a single check pass or render build over an immutable corpus tree.
#[derive(Debug, Default, Clone)]
pub struct PageCache {
    pages: BTreeMap<(VersionId, u32), PreparedPage>,
}

impl PageCache {
    /// Creates an empty page cache.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pages: BTreeMap::new(),
        }
    }

    /// Returns the cached [`PreparedPage`] for `(vid, page_num)`, preparing and storing it on
    /// first access.
    pub fn get_or_prepare(
        &mut self,
        vid: &VersionId,
        page_num: u32,
        page_text: &str,
    ) -> &PreparedPage {
        let key = (vid.clone(), page_num);
        self.pages
            .entry(key)
            .or_insert_with(|| PreparedPage::new(page_text))
    }

    /// Returns the cached [`PreparedPage`] for `(vid, page_num)` if already prepared.
    #[must_use]
    pub fn get(&self, vid: &VersionId, page_num: u32) -> Option<&PreparedPage> {
        self.pages.get(&(vid.clone(), page_num))
    }

    /// Searches for `quote` across `pages` within `within`, populating the cache on first visit
    /// to each page. Produces spans identical to [`find`].
    pub fn find_cached(
        &mut self,
        vid: &VersionId,
        quote: &str,
        pages: &[&str],
        within: RangeInclusive<u32>,
    ) -> Option<Span> {
        let (page_start, page_end, norm_quote) = prepare_search(quote, pages, within)?;
        for page_num in page_start..=page_end {
            let Ok(page_idx) = usize::try_from(page_num.saturating_sub(1)) else {
                continue;
            };
            let Some(&page_text) = pages.get(page_idx) else {
                continue;
            };
            let prepared = self.get_or_prepare(vid, page_num, page_text);
            if let Some(span) = prepared.find_normalised(page_text, norm_quote.as_str(), page_num) {
                return Some(span);
            }
        }
        None
    }

    /// Searches for `quote` across `pages` within `within`, reusing cached [`PreparedPage`]s
    /// when present and falling back to on-the-fly normalisation otherwise. Produces spans
    /// identical to [`find`].
    #[must_use]
    pub fn find_prepared(
        &self,
        vid: &VersionId,
        quote: &str,
        pages: &[&str],
        within: RangeInclusive<u32>,
    ) -> Option<Span> {
        let (page_start, page_end, norm_quote) = prepare_search(quote, pages, within)?;
        for page_num in page_start..=page_end {
            let Ok(page_idx) = usize::try_from(page_num.saturating_sub(1)) else {
                continue;
            };
            let Some(&page_text) = pages.get(page_idx) else {
                continue;
            };
            let span = match self.get(vid, page_num) {
                Some(prepared) => {
                    prepared.find_normalised(page_text, norm_quote.as_str(), page_num)
                }
                None => match_on_page(norm_quote.as_str(), page_text, page_num),
            };
            if let Some(span) = span {
                return Some(span);
            }
        }
        None
    }
}

fn prepare_search(
    quote: &str,
    pages: &[&str],
    within: RangeInclusive<u32>,
) -> Option<(u32, u32, String)> {
    if within.is_empty() {
        return None;
    }
    let start_page = *within.start();
    let end_page = *within.end();
    if start_page > end_page || end_page == 0 {
        return None;
    }
    let page_start = start_page.max(1);
    let num_pages = u32::try_from(pages.len()).unwrap_or(u32::MAX);
    if num_pages == 0 {
        return None;
    }
    let page_end = end_page.min(num_pages);
    if page_start > page_end {
        return None;
    }
    let norm_quote = normalise(quote);
    if norm_quote.is_empty() {
        return None;
    }
    Some((page_start, page_end, norm_quote))
}

fn match_on_page(norm_quote: &str, page_text: &str, page_num: u32) -> Option<Span> {
    PreparedPage::new(page_text).find_normalised(page_text, norm_quote, page_num)
}

/// Normalises `text` for quote matching according to the Corpus specification.
#[must_use]
pub fn normalise(text: &str) -> String {
    normalise_with_offsets(text).0
}

/// Searches for `quote` across `pages` restricted to the 1-based page range `within`.
///
/// Each line-end hyphen is tried independently (kept with break as space, kept and joined,
/// removed and joined, in that order) and the leftmost match on the first page in range is returned.
#[must_use]
pub fn find(quote: &str, pages: &[&str], within: RangeInclusive<u32>) -> Option<Span> {
    let (page_start, page_end, norm_quote) = prepare_search(quote, pages, within)?;

    for page_num in page_start..=page_end {
        let Ok(page_idx) = usize::try_from(page_num.saturating_sub(1)) else {
            continue;
        };
        let Some(&page_text) = pages.get(page_idx) else {
            continue;
        };

        if let Some(span) = match_on_page(norm_quote.as_str(), page_text, page_num) {
            return Some(span);
        }
    }

    None
}

/// Resolves a citation locator string against an extraction record.
///
/// # Errors
///
/// Returns [`Code::Fb0304`] when a page number exceeds `extraction.page_count`
/// or when a section label cannot be found in `extraction.locators`.
pub fn locator_resolves(
    extraction: &ExtractionToml,
    locator: &str,
) -> Result<Option<RangeInclusive<u32>>, Code> {
    if extraction.method.name() == crate::extraction::methods::XLSX_SHEETS {
        let trimmed = locator.trim();
        if let Some(body) = trimmed.strip_prefix("sheet ") {
            crate::extraction::xlsx_sheets::locate::cells(extraction, body.trim())
                .map_err(|_| Code::Fb0311)?;
            return Ok(None);
        }
        if let Some(key) = trimmed.strip_prefix("rec ") {
            crate::extraction::xlsx_sheets::locate::rec(extraction, key.trim())
                .map_err(|_| Code::Fb0311)?;
            return Ok(None);
        }
    }

    let Ok(parsed) = Locator::parse(locator) else {
        return Ok(None);
    };

    match parsed {
        Locator::Page(page) => {
            if page < 1 || page > extraction.page_count {
                return Err(Code::Fb0304);
            }
            Ok(Some(page..=page))
        }
        Locator::PageRange { start, end } => {
            if start < 1 || end > extraction.page_count || start > end {
                return Err(Code::Fb0304);
            }
            Ok(Some(start..=end))
        }
        Locator::Section(text) => {
            let label = if let Some(rest) = text.strip_prefix("sec. ") {
                rest
            } else if let Some(rest) = text.strip_prefix("§ ") {
                rest
            } else if let Some(rest) = text.strip_prefix("para. ") {
                rest
            } else {
                text.as_str()
            };
            let norm_label: String = label.nfc().collect();
            if let Some(pages) = extraction.locators.get(&norm_label) {
                return Ok(Some(pages.first..=pages.last));
            }
            for (key, pages) in &extraction.locators {
                let norm_key: String = key.nfc().collect();
                if norm_key == norm_label {
                    return Ok(Some(pages.first..=pages.last));
                }
            }
            Err(Code::Fb0304)
        }
        Locator::Record(text) => {
            let key = text.strip_prefix("rec ").unwrap_or(&text).trim();
            if extraction.method.name() == crate::extraction::methods::CSV_ROWS {
                crate::extraction::csv_rows::resolve(extraction, key).map_err(|_| Code::Fb0311)?;
            }
            Ok(None)
        }
        Locator::Sheet(_) | Locator::Field(_) | Locator::Extension { .. } => Ok(None),
    }
}

/// The unsupported-extension fact of `locator` (its kind and decoded payload), or None for any other locator or text that does not parse. An extension locator is never a successful locator or quote match.
#[must_use]
pub fn unsupported_extension(locator: &str) -> Option<crate::schema::locator::ExtensionResolution> {
    Locator::parse(locator).ok()?.resolve_extension()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalise_matches_private_with_offsets() {
        let sample = "The \u{201C}quick\u{201D} brown   fox\u{2014}jumped.";
        let (with_offsets, _) = normalise_with_offsets(sample);
        assert_eq!(normalise(sample), with_offsets);
    }

    #[test]
    fn page_cache_matches_find_across_hyphens_and_pages() {
        let vid = VersionId::parse("S-0001-v1").expect("valid version id");
        let p1 = "Intro line with co-\noperation and well-\nknown hyphenated terms.";
        let p2 =
            "Second page carries \u{201C}exact\u{201D}   phrase\u{2014}and multi-\nline break.";
        let pages = [p1, p2];
        let cases = [
            ("cooperation", 1..=2),
            ("well-known", 1..=2),
            ("co- operation", 1..=2),
            ("\"exact\" phrase-and multiline break", 1..=2),
            ("missing text", 1..=2),
            ("", 1..=2),
            ("cooperation", 0..=0),
            ("cooperation", RangeInclusive::new(3, 2)),
            ("cooperation", 5..=6),
            ("cooperation", 0..=2),
        ];
        // Exercise cache-miss fallback on an empty PageCache before populating.
        let empty_cache = PageCache::new();
        for (q, range) in &cases {
            assert_eq!(
                empty_cache.find_prepared(&vid, q, &pages, range.clone()),
                find(q, &pages, range.clone()),
                "empty find_prepared mismatch for {q:?} in {range:?}"
            );
        }
        let mut cache = PageCache::new();
        for (q, range) in cases {
            let direct = find(q, &pages, range.clone());
            let cached = cache.find_cached(&vid, q, &pages, range.clone());
            let prepared = cache.find_prepared(&vid, q, &pages, range.clone());
            assert_eq!(
                cached, direct,
                "find_cached mismatch for {q:?} in {range:?}"
            );
            assert_eq!(
                prepared, direct,
                "find_prepared mismatch for {q:?} in {range:?}"
            );
        }
    }

    #[test]
    fn locator_resolves_handles_nfc_and_nfd_keys() {
        let mut locators = BTreeMap::new();
        locators.insert(
            "42.804".to_owned(),
            crate::extraction::LocatorPages { first: 1, last: 2 },
        );
        // NFD-encoded key ("cafe\u{0301}") must still match an NFC query ("caf\u{00E9}").
        locators.insert(
            "cafe\u{0301}".to_owned(),
            crate::extraction::LocatorPages { first: 3, last: 4 },
        );
        let extraction = crate::extraction::Extraction {
            method: "plain",
            pages: (1..=4)
                .map(|number| crate::extraction::PageText {
                    number,
                    text: format!("Page {number} synthetic text."),
                })
                .collect(),
            table: None,
        };
        let record = crate::extraction::build_record(
            &extraction,
            "plain",
            "1",
            "0000000000000000000000000000000000000000000000000000000000000000",
            &locators,
        );
        let parsed = ExtractionToml::parse(&record.render()).expect("valid extraction.toml");
        assert_eq!(locator_resolves(&parsed, "§ 42.804"), Ok(Some(1..=2)));
        assert_eq!(
            locator_resolves(&parsed, "sec. caf\u{00E9}"),
            Ok(Some(3..=4))
        );
        assert_eq!(locator_resolves(&parsed, "§ 99.999"), Err(Code::Fb0304));
    }
}
