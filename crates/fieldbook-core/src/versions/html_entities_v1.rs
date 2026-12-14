//! Retained implementation of the `html-entities@1` extractor (published compatibility binding).
//!
//! **Responsibility.** Byte-to-text HTML extraction matching `html-strip@1` tag stripping, block
//! and cell separation, and whitespace cleaning, plus decoding standard HTML named entities
//! (typographic quotes, dashes, accented Latin-1 letters, symbols, and arrows). A change of
//! these bytes is a new version in its own file; this file and its archived vectors stay
//! executable.
//!
//! **Rules.** Pure: no I/O. Input original size is capped at [`MAX_ORIGINAL_BYTES`].

use crate::extraction::{ExtractError, Extraction, PageText};

/// The v1 size cap, frozen; a change is a new version.
pub const MAX_ORIGINAL_BYTES: u64 = 33_554_432;

/// Canonical extraction method name (`html-entities`).
pub const METHOD: &str = "html-entities";

/// Extract the single page of text from HTML original bytes (`html-entities@1`).
///
/// # Errors
///
/// [`ExtractError::TooLarge`] over the size cap and [`ExtractError::NotText`] for bytes that are
/// not UTF-8.
pub fn extract(bytes: &[u8]) -> Result<Extraction, ExtractError> {
    let len = u64::try_from(bytes.len()).map_err(|_| ExtractError::TooLarge { bytes: u64::MAX })?;
    if len > MAX_ORIGINAL_BYTES {
        return Err(ExtractError::TooLarge { bytes: len });
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ExtractError::NotText)?;
    let stripped = strip_html(text);
    Ok(Extraction {
        method: METHOD,
        pages: vec![PageText {
            number: 1,
            text: stripped,
        }],
        table: None,
    })
}

fn is_block_tag(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "br"
            | "li"
            | "ul"
            | "ol"
            | "tr"
            | "table"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "title"
            | "blockquote"
            | "pre"
            | "hr"
            | "dt"
            | "dd"
            | "body"
            | "head"
            | "html"
            | "thead"
            | "tbody"
            | "tfoot"
            | "form"
            | "nav"
            | "main"
            | "aside"
            | "figure"
            | "figcaption"
    )
}

fn is_cell_tag(name: &str) -> bool {
    matches!(name, "td" | "th")
}

/// Decodes standard HTML named character references to their Unicode scalar value.
fn decode_named_entity(entity: &str) -> Option<char> {
    match entity {
        // Core XML/HTML entities
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" | "ensp" | "emsp" | "thinsp" => Some(' '),
        // Typographic quotes, dashes, punctuation, and symbols
        "lsquo" => Some('\u{2018}'),
        "rsquo" => Some('\u{2019}'),
        "sbquo" => Some('\u{201A}'),
        "ldquo" => Some('\u{201C}'),
        "rdquo" => Some('\u{201D}'),
        "bdquo" => Some('\u{201E}'),
        "lsaquo" => Some('\u{2039}'),
        "rsaquo" => Some('\u{203A}'),
        "laquo" => Some('\u{00AB}'),
        "raquo" => Some('\u{00BB}'),
        "ndash" => Some('\u{2013}'),
        "mdash" => Some('\u{2014}'),
        "hellip" => Some('\u{2026}'),
        "bull" => Some('\u{2022}'),
        "middot" => Some('\u{00B7}'),
        "dagger" => Some('\u{2020}'),
        "Dagger" => Some('\u{2021}'),
        "permil" => Some('\u{2030}'),
        "prime" => Some('\u{2032}'),
        "Prime" => Some('\u{2033}'),
        "sect" => Some('\u{00A7}'),
        "para" => Some('\u{00B6}'),
        "copy" => Some('\u{00A9}'),
        "reg" => Some('\u{00AE}'),
        "trade" => Some('\u{2122}'),
        "deg" => Some('\u{00B0}'),
        "plusmn" => Some('\u{00B1}'),
        "times" => Some('\u{00D7}'),
        "divide" => Some('\u{00F7}'),
        "minus" => Some('\u{2212}'),
        "le" => Some('\u{2264}'),
        "ge" => Some('\u{2265}'),
        "ne" => Some('\u{2260}'),
        "approx" => Some('\u{2248}'),
        "larr" => Some('\u{2190}'),
        "uarr" => Some('\u{2191}'),
        "rarr" => Some('\u{2192}'),
        "darr" => Some('\u{2193}'),
        "harr" => Some('\u{2194}'),
        "frac14" => Some('\u{00BC}'),
        "frac12" => Some('\u{00BD}'),
        "frac34" => Some('\u{00BE}'),
        "cent" => Some('\u{00A2}'),
        "pound" => Some('\u{00A3}'),
        "curren" => Some('\u{00A4}'),
        "yen" => Some('\u{00A5}'),
        "euro" => Some('\u{20AC}'),
        "brvbar" => Some('\u{00A6}'),
        "not" => Some('\u{00AC}'),
        "shy" => Some('\u{00AD}'),
        "macr" => Some('\u{00AF}'),
        "sup2" => Some('\u{00B2}'),
        "sup3" => Some('\u{00B3}'),
        "acute" => Some('\u{00B4}'),
        "micro" => Some('\u{00B5}'),
        "cedil" => Some('\u{00B8}'),
        "sup1" => Some('\u{00B9}'),
        "ordf" => Some('\u{00AA}'),
        "ordm" => Some('º'),
        "iexcl" => Some('\u{00A1}'),
        "iquest" => Some('\u{00BF}'),
        // Latin-1 letters
        "Agrave" => Some('\u{00C0}'),
        "Aacute" => Some('\u{00C1}'),
        "Acirc" => Some('\u{00C2}'),
        "Atilde" => Some('\u{00C3}'),
        "Auml" => Some('\u{00C4}'),
        "Aring" => Some('\u{00C5}'),
        "AElig" => Some('\u{00C6}'),
        "Ccedil" => Some('\u{00C7}'),
        "Egrave" => Some('\u{00C8}'),
        "Eacute" => Some('\u{00C9}'),
        "Ecirc" => Some('\u{00CA}'),
        "Euml" => Some('\u{00CB}'),
        "Igrave" => Some('\u{00CC}'),
        "Iacute" => Some('\u{00CD}'),
        "Icirc" => Some('\u{00CE}'),
        "Iuml" => Some('\u{00CF}'),
        "Ntilde" => Some('\u{00D1}'),
        "Ograve" => Some('\u{00D2}'),
        "Oacute" => Some('\u{00D3}'),
        "Ocirc" => Some('\u{00D4}'),
        "Otilde" => Some('\u{00D5}'),
        "Ouml" => Some('\u{00D6}'),
        "Oslash" => Some('\u{00D8}'),
        "Ugrave" => Some('\u{00D9}'),
        "Uacute" => Some('\u{00DA}'),
        "Ucirc" => Some('\u{00DB}'),
        "Uuml" => Some('\u{00DC}'),
        "Yacute" => Some('\u{00DD}'),
        "szlig" => Some('\u{00DF}'),
        "agrave" => Some('\u{00E0}'),
        "aacute" => Some('\u{00E1}'),
        "acirc" => Some('\u{00E2}'),
        "atilde" => Some('\u{00E3}'),
        "auml" => Some('\u{00E4}'),
        "aring" => Some('\u{00E5}'),
        "aelig" => Some('\u{00E6}'),
        "ccedil" => Some('\u{00E7}'),
        "egrave" => Some('\u{00E8}'),
        "eacute" => Some('\u{00E9}'),
        "ecirc" => Some('\u{00EA}'),
        "euml" => Some('\u{00EB}'),
        "igrave" => Some('\u{00EC}'),
        "iacute" => Some('\u{00ED}'),
        "icirc" => Some('\u{00EE}'),
        "iuml" => Some('\u{00EF}'),
        "ntilde" => Some('\u{00F1}'),
        "ograve" => Some('\u{00F2}'),
        "oacute" => Some('\u{00F3}'),
        "ocirc" => Some('\u{00F4}'),
        "otilde" => Some('\u{00F5}'),
        "ouml" => Some('\u{00F6}'),
        "oslash" => Some('\u{00F8}'),
        "ugrave" => Some('\u{00F9}'),
        "uacute" => Some('\u{00FA}'),
        "ucirc" => Some('\u{00FB}'),
        "uuml" => Some('\u{00FC}'),
        "yacute" => Some('\u{00FD}'),
        "yuml" => Some('\u{00FF}'),
        "OElig" => Some('\u{0152}'),
        "oelig" => Some('\u{0153}'),
        _ => None,
    }
}

fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;

    while pos < input.len() {
        let Some(rest) = input.get(pos..) else {
            break;
        };

        if rest.starts_with('<') {
            if let Some(after_comment) = rest.strip_prefix("<!--") {
                if let Some(comment_end) = after_comment.find("-->") {
                    pos += 4 + comment_end + 3;
                } else {
                    break;
                }
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                if let Some(tag_end) = rest.find('>') {
                    pos += tag_end + 1;
                } else {
                    break;
                }
            } else {
                let second_byte = rest.as_bytes().get(1).copied();
                if matches!(second_byte, Some(b) if b.is_ascii_alphabetic() || b == b'/') {
                    let mut in_quote: Option<u8> = None;
                    let mut tag_end: Option<usize> = None;
                    for (idx, &byte) in rest.as_bytes().iter().enumerate().skip(1) {
                        if let Some(q) = in_quote {
                            if byte == q {
                                in_quote = None;
                            }
                        } else if byte == b'"' || byte == b'\'' {
                            in_quote = Some(byte);
                        } else if byte == b'>' {
                            tag_end = Some(idx);
                            break;
                        }
                    }

                    let Some(end_idx) = tag_end else {
                        break;
                    };

                    let tag_inner = rest.get(1..end_idx).unwrap_or("");
                    let is_closing = tag_inner.starts_with('/');
                    let after_slash = if is_closing {
                        tag_inner.get(1..).unwrap_or("")
                    } else {
                        tag_inner
                    };
                    let trimmed_name = after_slash.trim_start();
                    let tag_name_len = trimmed_name
                        .find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                        .unwrap_or(trimmed_name.len());
                    let tag_name = trimmed_name
                        .get(..tag_name_len)
                        .unwrap_or("")
                        .to_ascii_lowercase();

                    if !is_closing && (tag_name == "script" || tag_name == "style") {
                        pos += end_idx + 1;
                        if tag_inner.trim_end().ends_with('/') {
                            // XML empty-element form: complete tag, opens no skip region.
                        } else {
                            let closing_name = if tag_name == "script" {
                                "script"
                            } else {
                                "style"
                            };
                            let mut found_close = false;
                            let mut search_offset = 0;
                            while let Some(current_rest) = input.get(pos + search_offset..) {
                                if let Some(rel_idx) = current_rest.find("</") {
                                    let candidate_start = search_offset + rel_idx;
                                    if let Some(after_open) = input.get(pos + candidate_start + 2..)
                                    {
                                        let name_len = closing_name.len();
                                        if after_open.len() >= name_len
                                            && after_open.get(..name_len).is_some_and(|s| {
                                                s.eq_ignore_ascii_case(closing_name)
                                            })
                                        {
                                            let rest_after =
                                                after_open.get(name_len..).unwrap_or("");
                                            let next_char = rest_after.chars().next();
                                            if matches!(
                                                next_char,
                                                None | Some('>' | '/' | ' ' | '\t' | '\r' | '\n')
                                            ) && let Some(close_gt) = rest_after.find('>')
                                            {
                                                pos +=
                                                    candidate_start + 2 + name_len + close_gt + 1;
                                                found_close = true;
                                                break;
                                            }
                                        }
                                    }
                                    search_offset = candidate_start + 2;
                                } else {
                                    break;
                                }
                            }
                            if !found_close {
                                break;
                            }
                        }
                    } else {
                        pos += end_idx + 1;
                        if is_block_tag(&tag_name) {
                            out.push('\n');
                        } else if is_cell_tag(&tag_name) {
                            out.push(' ');
                        }
                    }
                } else {
                    out.push('<');
                    pos += 1;
                }
            }
        } else if rest.starts_with('&') {
            let after_amp = rest.get(1..).unwrap_or("");
            let mut semi_pos: Option<usize> = None;
            for (idx, ch) in after_amp.char_indices() {
                if ch == ';' {
                    semi_pos = Some(idx);
                    break;
                }
                if ch.is_whitespace() || ch == '<' || ch == '&' || idx > 32 {
                    break;
                }
            }

            if let Some(semi_idx) = semi_pos {
                let entity = after_amp.get(..semi_idx).unwrap_or("");
                let full_entity_len = 1 + semi_idx + 1;
                if let Some(decoded) = decode_named_entity(entity) {
                    out.push(decoded);
                    pos += full_entity_len;
                } else if entity.starts_with("#x") || entity.starts_with("#X") {
                    let hex_str = entity.get(2..).unwrap_or("");
                    if let Ok(val) = u32::from_str_radix(hex_str, 16)
                        && let Some(ch) = char::from_u32(val)
                        && ch != '\0'
                    {
                        out.push(ch);
                    } else {
                        out.push_str(rest.get(..full_entity_len).unwrap_or(""));
                    }
                    pos += full_entity_len;
                } else if let Some(dec_str) = entity.strip_prefix('#') {
                    if let Ok(val) = dec_str.parse::<u32>()
                        && let Some(ch) = char::from_u32(val)
                        && ch != '\0'
                    {
                        out.push(ch);
                    } else {
                        out.push_str(rest.get(..full_entity_len).unwrap_or(""));
                    }
                    pos += full_entity_len;
                } else {
                    out.push_str(rest.get(..full_entity_len).unwrap_or(""));
                    pos += full_entity_len;
                }
            } else {
                out.push('&');
                pos += 1;
            }
        } else {
            let ch = rest.chars().next().unwrap_or(' ');
            out.push(ch);
            pos += ch.len_utf8();
        }
    }

    clean_html_text(&out)
}

fn clean_html_text(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in raw.split('\n') {
        let mut cleaned_line = String::with_capacity(line.len());
        let mut in_ws = false;
        for ch in line.chars() {
            if ch == ' ' || ch == '\t' || ch == '\r' {
                if !in_ws {
                    cleaned_line.push(' ');
                    in_ws = true;
                }
            } else {
                cleaned_line.push(ch);
                in_ws = false;
            }
        }
        lines.push(cleaned_line.trim().to_owned());
    }

    let Some(start) = lines.iter().position(|l| !l.is_empty()) else {
        return String::new();
    };
    let end = lines.iter().rposition(|l| !l.is_empty()).unwrap_or(start);
    let Some(slice) = lines.get(start..=end) else {
        return String::new();
    };

    let mut result_lines: Vec<&str> = Vec::new();
    let mut last_was_empty = false;
    for l in slice {
        if l.is_empty() {
            if !last_was_empty {
                result_lines.push("");
                last_was_empty = true;
            }
        } else {
            result_lines.push(l.as_str());
            last_was_empty = false;
        }
    }

    if result_lines.is_empty() {
        String::new()
    } else {
        let mut out = result_lines.join("\n");
        out.push('\n');
        out
    }
}
