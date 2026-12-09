//! Pure sentence splitter and abstention detector for `assist::cite_check`.
//!
//! **Rules.** Pure: no I/O, no clock, no panics on any UTF-8 input.

/// A single sentence extracted from an answer, with byte offsets into the original answer string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sentence {
    /// Trimmed sentence text.
    pub text: String,
    /// 0-based start byte offset of `text` in the original answer.
    pub start: usize,
    /// 0-based exclusive end byte offset of `text` in the original answer.
    pub end: usize,
}

/// Canonical abstention phrase (case-insensitive match, trailing full stop optional).
const ABSTENTION_LOWER: &str = "not established in the library";

/// Returns `true` when `sentence` contains the canonical abstention phrase in any case,
/// with or without a trailing full stop.
#[must_use]
pub fn is_abstention(sentence: &str) -> bool {
    sentence.to_ascii_lowercase().contains(ABSTENTION_LOWER)
}

/// Splits `answer` into sentences following the rules of `handoff-cite-check` step 2:
///
/// - Headings (lines starting with `#` after optional spaces) and empty lines are skipped and
///   terminate any in-progress sentence.
/// - A blank line or a list marker at the start of a line (`- `, `* `, `+ `, `1. `, `1) `)
///   starts a new sentence.
/// - A sentence ends at `.`, `!`, or `?` followed by whitespace or end-of-input, except:
///   - inside a citation bracket `[...]`,
///   - after `p`, `pp`, `sec`, or `no` (case-insensitive word boundary),
///   - between ASCII digits (e.g. `3.14`, `52.245`).
#[must_use]
pub fn split(answer: &str) -> Vec<Sentence> {
    let mut out = Vec::new();
    let bytes = answer.as_bytes();
    let len = bytes.len();
    if len == 0 {
        return out;
    }

    // Collect line spans (start, end excluding line endings).
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut pos = 0;
    while pos < len {
        let line_start = pos;
        while pos < len && bytes[pos] != b'\n' {
            pos += 1;
        }
        let mut line_end = pos;
        if line_end > line_start && bytes[line_end - 1] == b'\r' {
            line_end -= 1;
        }
        lines.push((line_start, line_end));
        if pos < len && bytes[pos] == b'\n' {
            pos += 1;
        }
    }

    // Group contiguous non-heading, non-empty lines into blocks; split on list markers.
    let mut block_start: Option<usize> = None;
    let mut block_end: usize = 0;

    for &(l_start, l_end) in &lines {
        let line = &answer[l_start..l_end];
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            if let Some(bs) = block_start.take() {
                split_block(answer, bs, block_end, &mut out);
            }
            continue;
        }

        if let Some(marker_len) = list_marker_prefix_len(line) {
            if let Some(bs) = block_start.take() {
                split_block(answer, bs, block_end, &mut out);
            }
            let item_start = l_start + marker_len;
            block_start = Some(item_start);
            block_end = l_end;
        } else if block_start.is_none() {
            block_start = Some(l_start);
            block_end = l_end;
        } else {
            block_end = l_end;
        }
    }

    if let Some(bs) = block_start {
        split_block(answer, bs, block_end, &mut out);
    }

    out
}

fn list_marker_prefix_len(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    if matches!(bytes[i], b'-' | b'*' | b'+') && i + 1 < bytes.len() && bytes[i + 1] == b' ' {
        return Some(i + 2);
    }
    if bytes[i].is_ascii_digit() {
        let mut j = i;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j + 1 < bytes.len() && matches!(bytes[j], b'.' | b')') && bytes[j + 1] == b' ' {
            return Some(j + 2);
        }
    }
    None
}

fn split_block(answer: &str, start: usize, end: usize, out: &mut Vec<Sentence>) {
    if start >= end {
        return;
    }
    let slice = &answer[start..end];
    let bytes = slice.as_bytes();
    let mut bracket_depth: usize = 0;
    let mut seg_start: usize = 0;

    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'[' {
            bracket_depth = bracket_depth.saturating_add(1);
            i += 1;
            continue;
        }
        if b == b']' {
            bracket_depth = bracket_depth.saturating_sub(1);
            i += 1;
            continue;
        }

        if bracket_depth == 0 && matches!(b, b'.' | b'!' | b'?') {
            let next_is_boundary = i + 1 >= bytes.len()
                || slice[i + 1..]
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace);

            let is_exception =
                b == b'.' && (is_digit_dot_digit(bytes, i) || is_abbrev_before_dot(bytes, i));

            if next_is_boundary && !is_exception {
                push_trimmed(answer, start + seg_start, start + i + 1, out);
                seg_start = i + 1;
            }
        }
        i += 1;
    }

    if seg_start < bytes.len() {
        push_trimmed(answer, start + seg_start, end, out);
    }
}

fn is_digit_dot_digit(bytes: &[u8], dot_idx: usize) -> bool {
    dot_idx > 0
        && dot_idx + 1 < bytes.len()
        && bytes[dot_idx - 1].is_ascii_digit()
        && bytes[dot_idx + 1].is_ascii_digit()
}

fn is_abbrev_before_dot(bytes: &[u8], dot_idx: usize) -> bool {
    let mut word_start = dot_idx;
    while word_start > 0 && bytes[word_start - 1].is_ascii_alphabetic() {
        word_start -= 1;
    }
    if word_start == dot_idx {
        return false;
    }
    // Must not be preceded by another alphanumeric or underscore.
    if word_start > 0
        && (bytes[word_start - 1].is_ascii_alphanumeric() || bytes[word_start - 1] == b'_')
    {
        return false;
    }
    let word = &bytes[word_start..dot_idx];
    word.eq_ignore_ascii_case(b"p")
        || word.eq_ignore_ascii_case(b"pp")
        || word.eq_ignore_ascii_case(b"sec")
        || word.eq_ignore_ascii_case(b"no")
}

fn push_trimmed(answer: &str, mut start: usize, mut end: usize, out: &mut Vec<Sentence>) {
    if start >= end {
        return;
    }
    let slice = &answer[start..end];
    let lead = slice.len() - slice.trim_start().len();
    start += lead;
    let slice = &answer[start..end];
    let trail = slice.len() - slice.trim_end().len();
    end -= trail;
    if start < end {
        out.push(Sentence {
            text: answer[start..end].to_owned(),
            start,
            end,
        });
    }
}
