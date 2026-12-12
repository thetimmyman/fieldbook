//! Optional, removable brand layer (`brand.toml`, `assets/brand.css`, optional logo).
//!
//! Keeps the repository company-agnostic while allowing any local or hosted build to supply a
//! custom color palette, product title/subtitle, and logo asset via `--brand DIR`.
//!
//! Pure: values and bytes in, CSS and header view out (no filesystem I/O).

use serde::Deserialize;

use crate::frame::PRODUCT_TITLE;

/// Default subtitle shown under the brand title in the sidebar.
pub const DEFAULT_SUBTITLE: &str = "Finance knowledge book";

/// Site-relative path of the generated brand stylesheet (always emitted so every page can link it).
pub const BRAND_CSS_PATH: &str = "assets/brand.css";

/// Default bytes written to `assets/brand.css` when no brand layer is supplied.
pub const DEFAULT_BRAND_CSS: &str = include_str!("../assets/theme.css");

/// Allowed raster image extensions for a supplied brand logo (no `.svg` renderable markup, `FB0601`).
const ALLOWED_LOGO_EXTS: [&str; 4] = ["png", "webp", "jpg", "jpeg"];

/// Brand logo bytes and site-relative output path (`assets/brand-logo.<ext>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandLogo {
    /// Site-relative path (`assets/brand-logo.<ext>`).
    pub path: String,
    /// Accessible alternative text for the logo image.
    pub alt: String,
    /// Raw image bytes.
    pub bytes: Vec<u8>,
}

impl BrandLogo {
    /// Constructs a [`BrandLogo`] if `ext` is an allowed image extension.
    #[must_use]
    pub fn from_ext(ext: &str, alt: impl Into<String>, bytes: Vec<u8>) -> Option<Self> {
        let lower = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        if !ALLOWED_LOGO_EXTS.contains(&lower.as_str()) || bytes.is_empty() {
            return None;
        }
        Some(Self {
            path: format!("assets/brand-logo.{lower}"),
            alt: alt.into(),
            bytes,
        })
    }
}

/// Optional color token overrides for the brand layer.
///
/// Values must pass [`is_safe_css_color`] so untrusted strings cannot break out of CSS rules.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrandPalette {
    /// Sidebar background color (light mode).
    pub sidebar_bg: Option<String>,
    /// Sidebar hover/elevated surface color.
    pub sidebar_surface: Option<String>,
    /// Sidebar primary text color.
    pub sidebar_fg: Option<String>,
    /// Sidebar muted text color.
    pub sidebar_muted: Option<String>,
    /// Sidebar hairline border color.
    pub sidebar_border: Option<String>,
    /// Sidebar active item background color.
    pub sidebar_active_bg: Option<String>,
    /// Sidebar active item text color.
    pub sidebar_active_fg: Option<String>,
    /// Primary accent color (light mode).
    pub accent: Option<String>,
    /// Primary accent hover color (light mode).
    pub accent_hover: Option<String>,
    /// Soft accent surface color (light mode).
    pub accent_soft: Option<String>,
    /// Foreground text on accent surfaces.
    pub accent_fg: Option<String>,
    /// Primary accent color (dark mode).
    pub accent_dark: Option<String>,
    /// Primary accent hover color (dark mode).
    pub accent_dark_hover: Option<String>,
    /// Soft accent surface color (dark mode).
    pub accent_dark_soft: Option<String>,
    /// Secondary brand highlight stripe/accent color (light mode).
    pub brand_highlight: Option<String>,
    /// Secondary brand highlight stripe/accent color (dark mode).
    pub brand_highlight_dark: Option<String>,
    /// Hero banner gradient start color.
    pub hero_start: Option<String>,
    /// Hero banner gradient end color.
    pub hero_end: Option<String>,
    /// Primary chart series color (light mode).
    pub chart_1: Option<String>,
    /// Primary chart series color (dark mode).
    pub chart_1_dark: Option<String>,
    /// Secondary chart series color (light mode).
    pub chart_2: Option<String>,
    /// Secondary chart series color (dark mode).
    pub chart_2_dark: Option<String>,
    /// Page canvas background (light mode).
    pub bg: Option<String>,
    /// Card surface background (light mode).
    pub surface: Option<String>,
    /// Secondary surface background (light mode).
    pub surface_2: Option<String>,
}

/// Pure brand configuration passed to [`crate::site::render_with_brand`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrandConfig {
    /// Optional product title override (defaults to `"Fieldbook"`).
    pub name: Option<String>,
    /// Optional subtitle override (defaults to `"Finance knowledge book"`).
    pub subtitle: Option<String>,
    /// When `true` and `logo` is set, the wide logo image replaces the text title in the sidebar.
    pub logo_replaces_title: bool,
    /// Optional color palette overrides.
    pub palette: BrandPalette,
    /// Optional extra CSS appended inside the brand stylesheet.
    pub extra_css: Option<String>,
    /// Optional custom logo asset.
    pub logo: Option<BrandLogo>,
}

/// Lightweight brand presentation carried inside [`crate::nav::WikiNav`] for frame rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandHeader {
    /// Visible brand/product name.
    pub name: String,
    /// Visible subtitle under the brand name.
    pub subtitle: String,
    /// Site-relative logo path (`assets/brand-logo.<ext>`), if a custom logo is active.
    pub logo_path: Option<String>,
    /// Alt text for the custom logo.
    pub logo_alt: String,
    /// Whether the logo replaces the text title.
    pub logo_replaces_title: bool,
}

impl Default for BrandHeader {
    fn default() -> Self {
        Self {
            name: PRODUCT_TITLE.to_owned(),
            subtitle: DEFAULT_SUBTITLE.to_owned(),
            logo_path: None,
            logo_alt: PRODUCT_TITLE.to_owned(),
            logo_replaces_title: false,
        }
    }
}

/// Validates that `value` is a safe hex or `rgb`/`rgba` CSS color token.
#[must_use]
pub fn is_safe_css_color(value: &str) -> bool {
    let v = value.trim();
    if let Some(hex) = v.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if (v.starts_with("rgb(") || v.starts_with("rgba(")) && v.ends_with(')') {
        let inner = &v[v.find('(').map_or(0, |i| i + 1)..v.len() - 1];
        return !inner.is_empty()
            && inner
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b',' | b' ' | b'.' | b'%' | b'/'));
    }
    false
}

/// Validates a custom brand stylesheet against network-silence and local-packaging rules
/// (`FB0601` / AD-12).
///
/// Parses CSS tokens per CSS Syntax Level 3 (handling comments, backslash/hex escapes, and
/// string line continuations), rejects any `@import` directive (including escaped forms) and
/// any literal `http://` or `https://` reference, and inspects every resource-loading reference
/// (`url(...)`, `src(...)`, `image(...)`, `image-set(...)`, `-webkit-image-set(...)`).
///
/// Only clean relative references to the packaged brand logo file in `assets/` (for example
/// `"brand-logo.png"` or `"./brand-logo.png"` when `packaged_logo_file` is
/// `Some("brand-logo.png")`) are permitted; all URL schemes (`file:`, `http:`, `https:`, `ftp:`,
/// `smb:`, `data:`, `javascript:`, etc.), scheme-relative URLs (`//...`), Windows UNC or drive
/// paths, absolute paths, parent-directory traversals, dynamic `var(...)`/`env(...)`/`attr(...)`
/// URL functions, and non-packaged references are rejected.
///
/// # Errors
///
/// Returns a diagnostic explanation naming why the stylesheet was refused.
pub fn validate_brand_stylesheet(
    css: &str,
    packaged_logo_file: Option<&str>,
) -> Result<(), String> {
    if css.contains('\0') {
        return Err("contains a NUL byte".to_owned());
    }
    let normalized = preprocess_css(css);
    let lower = normalized.to_ascii_lowercase();
    if lower.contains("http://") || lower.contains("https://") {
        return Err(
            "contains an http:// or https:// reference (prohibited by network silence)".to_owned(),
        );
    }
    let mut scanner = CssScanner::new(&normalized);
    scanner.scan_stylesheet(packaged_logo_file)
}

/// Maximum nesting depth for parenthesized expressions inside CSS image functions.
const MAX_CSS_IMAGE_FN_DEPTH: usize = 32;

/// Normalizes leading UTF-8 BOM and CRLF, CR, and FF to LF per CSS Syntax Level 3 §3.2–3.3.
fn preprocess_css(css: &str) -> String {
    let css = css.strip_prefix('\u{FEFF}').unwrap_or(css);
    let mut out = String::with_capacity(css.len());
    let mut chars = css.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                out.push('\n');
            }
            '\x0c' => out.push('\n'),
            other => out.push(other),
        }
    }
    out
}

fn validate_css_url_target(raw: &str, packaged_logo: Option<&str>) -> Result<(), String> {
    let target = raw.trim_matches(' ');
    if target.is_empty() {
        return Err("contains an empty CSS URL reference".to_owned());
    }
    if !target.is_ascii()
        || target
            .bytes()
            .any(|b| b < 0x20 || b == 0x7f || b.is_ascii_whitespace())
    {
        return Err(format!(
            "contains an invalid CSS URL reference `{target}` (control, whitespace, or non-ASCII characters are prohibited)"
        ));
    }
    if target.contains('\\') {
        return Err(format!(
            "contains a backslash or UNC CSS URL reference `{target}` (prohibited by network silence)"
        ));
    }
    if target.starts_with("//") {
        return Err(format!(
            "contains a scheme-relative CSS URL `{target}` (prohibited by network silence)"
        ));
    }
    if target.starts_with('/') {
        return Err(format!(
            "contains an absolute CSS URL path `{target}` (only packaged relative brand assets are permitted)"
        ));
    }
    if target.contains(':') {
        return Err(format!(
            "contains a schemed or drive-qualified CSS URL `{target}` (prohibited by network silence)"
        ));
    }
    if target.contains('%') || target.contains('?') || target.contains('#') {
        return Err(format!(
            "contains a non-canonical CSS URL `{target}` (percent-encoding, queries, and fragments are prohibited)"
        ));
    }
    let stripped = target.strip_prefix("./").unwrap_or(target);
    if stripped.is_empty()
        || stripped.contains('/')
        || stripped == "."
        || stripped == ".."
        || target.split('/').any(|seg| seg == "..")
    {
        return Err(format!(
            "contains a directory traversal or non-packaged CSS URL path `{target}`"
        ));
    }
    match packaged_logo {
        Some(expected) if stripped == expected => Ok(()),
        Some(expected) => Err(format!(
            "references non-packaged asset `{target}` (only packaged `{expected}` may be referenced)"
        )),
        None => Err(format!(
            "references non-packaged asset `{target}` (no packaged brand logo asset is configured)"
        )),
    }
}

struct CssScanner<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> CssScanner<'a> {
    const fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek_at(&self, byte_offset: usize) -> Option<char> {
        self.src.get(self.pos + byte_offset..)?.chars().next()
    }

    fn starts_with(&self, prefix: &str) -> bool {
        self.src[self.pos..].starts_with(prefix)
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    const fn is_whitespace(ch: char) -> bool {
        matches!(ch, ' ' | '\t' | '\n')
    }

    const fn is_ident_start_char(ch: char) -> bool {
        ch.is_ascii_alphabetic() || ch == '_' || !ch.is_ascii()
    }

    const fn is_ident_char(ch: char) -> bool {
        Self::is_ident_start_char(ch) || ch.is_ascii_digit() || ch == '-'
    }

    fn starts_ident_sequence(&self) -> bool {
        let Some(first) = self.peek() else {
            return false;
        };
        if Self::is_ident_start_char(first) {
            return true;
        }
        if first == '\\' {
            return self.peek_at(1) != Some('\n');
        }
        if first == '-' {
            let Some(second) = self.peek_at(1) else {
                return false;
            };
            if Self::is_ident_start_char(second) || second == '-' {
                return true;
            }
            if second == '\\' {
                return self.peek_at(2) != Some('\n');
            }
        }
        false
    }

    fn consume_whitespace(&mut self) {
        while self.peek().is_some_and(Self::is_whitespace) {
            let _ = self.next_char();
        }
    }

    fn consume_comment(&mut self) -> Result<(), String> {
        self.pos += 2;
        let Some(end_rel) = self.src[self.pos..].find("*/") else {
            return Err("contains an unterminated CSS comment".to_owned());
        };
        self.pos += end_rel + 2;
        Ok(())
    }

    fn consume_whitespace_and_comments(&mut self) -> Result<(), String> {
        loop {
            self.consume_whitespace();
            if self.starts_with("/*") {
                self.consume_comment()?;
            } else {
                break;
            }
        }
        Ok(())
    }

    /// Consumes an escaped code point after the leading `\` per CSS Syntax Level 3 §4.3.7.
    fn consume_escape(&mut self) -> Result<char, String> {
        let Some(first) = self.peek() else {
            return Err("contains an unterminated CSS escape sequence".to_owned());
        };
        if first == '\n' {
            return Err("contains an invalid CSS escape before newline".to_owned());
        }
        if first.is_ascii_hexdigit() {
            let mut value: u32 = 0;
            let mut digits = 0usize;
            while digits < 6 {
                let Some(ch) = self.peek() else {
                    break;
                };
                let Some(d) = ch.to_digit(16) else {
                    break;
                };
                let _ = self.next_char();
                value = (value << 4) | d;
                digits += 1;
            }
            if self.peek().is_some_and(Self::is_whitespace) {
                let _ = self.next_char();
            }
            let decoded = if value == 0 || value > 0x10_FFFF || (0xD800..=0xDFFF).contains(&value) {
                '\u{FFFD}'
            } else {
                char::from_u32(value).unwrap_or('\u{FFFD}')
            };
            return Ok(decoded);
        }
        Ok(self.next_char().unwrap_or('\u{FFFD}'))
    }

    /// Consumes a CSS identifier sequence with full escape decoding per §4.3.11.
    fn consume_ident(&mut self) -> Result<String, String> {
        let mut out = String::new();
        while let Some(ch) = self.peek() {
            if Self::is_ident_char(ch) {
                let _ = self.next_char();
                out.push(ch);
            } else if ch == '\\' && self.peek_at(1) != Some('\n') {
                let _ = self.next_char();
                out.push(self.consume_escape()?);
            } else {
                break;
            }
        }
        Ok(out)
    }

    /// Consumes a quoted CSS string literal after the opening quote per §4.3.5.
    fn consume_string(&mut self, quote: char) -> Result<String, String> {
        let mut out = String::new();
        while let Some(ch) = self.next_char() {
            if ch == quote {
                return Ok(out);
            }
            if ch == '\n' {
                return Err(
                    "contains an unterminated CSS string literal (unescaped newline)".to_owned(),
                );
            }
            if ch == '\\' {
                match self.peek() {
                    None => return Err("contains an unterminated CSS string escape".to_owned()),
                    Some('\n') => {
                        let _ = self.next_char();
                    }
                    Some(_) => out.push(self.consume_escape()?),
                }
            } else {
                out.push(ch);
            }
        }
        Err("contains an unterminated CSS string literal".to_owned())
    }

    /// Consumes the body and closing `)` of a `url(...)` token or function.
    fn consume_url_invocation(&mut self, packaged_logo: Option<&str>) -> Result<(), String> {
        self.consume_whitespace();
        match self.peek() {
            Some(q @ ('"' | '\'')) => {
                let _ = self.next_char();
                let target = self.consume_string(q)?;
                validate_css_url_target(&target, packaged_logo)?;
                self.consume_whitespace_and_comments()?;
                if self.next_char() != Some(')') {
                    return Err("contains malformed or unexpected arguments in url(...)".to_owned());
                }
                Ok(())
            }
            Some(_) => {
                let mut target = String::new();
                loop {
                    let Some(ch) = self.next_char() else {
                        return Err("contains an unterminated url(...)".to_owned());
                    };
                    if ch == ')' {
                        break;
                    }
                    if Self::is_whitespace(ch) {
                        self.consume_whitespace();
                        if self.next_char() != Some(')') {
                            return Err("contains a malformed unquoted url(...)".to_owned());
                        }
                        break;
                    }
                    if matches!(ch, '"' | '\'' | '(')
                        || matches!(ch as u32, 0x00..=0x08 | 0x0B | 0x0E..=0x1F | 0x7F)
                    {
                        return Err("contains a malformed unquoted url(...)".to_owned());
                    }
                    if ch == '\\' {
                        target.push(self.consume_escape()?);
                    } else {
                        target.push(ch);
                    }
                }
                validate_css_url_target(&target, packaged_logo)
            }
            None => Err("contains an unterminated url(...)".to_owned()),
        }
    }

    /// Consumes the body and closing `)` of a CSS Values 4 `src(...)` function.
    fn consume_src_invocation(&mut self, packaged_logo: Option<&str>) -> Result<(), String> {
        self.consume_whitespace_and_comments()?;
        let Some(q @ ('"' | '\'')) = self.next_char() else {
            return Err(
                "CSS src(...) must contain a single quoted packaged asset string".to_owned(),
            );
        };
        let target = self.consume_string(q)?;
        validate_css_url_target(&target, packaged_logo)?;
        self.consume_whitespace_and_comments()?;
        if self.next_char() != Some(')') {
            return Err("contains malformed or unexpected arguments in src(...)".to_owned());
        }
        Ok(())
    }

    /// Consumes `type("image/...")` inside `image-set(...)`.
    fn consume_type_invocation(&mut self) -> Result<(), String> {
        self.consume_whitespace_and_comments()?;
        let Some(q @ ('"' | '\'')) = self.next_char() else {
            return Err(
                "CSS type(...) inside image-set must contain a quoted MIME type".to_owned(),
            );
        };
        let mime = self.consume_string(q)?;
        let trimmed = mime.trim();
        let allowed = matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "image/png" | "image/webp" | "image/jpeg"
        );
        if !allowed {
            return Err(format!(
                "contains unsupported image-set MIME type `{trimmed}` (only image/png, image/webp, image/jpeg are permitted)"
            ));
        }
        self.consume_whitespace_and_comments()?;
        if self.next_char() != Some(')') {
            return Err("contains malformed arguments in type(...)".to_owned());
        }
        Ok(())
    }

    /// Consumes the body and closing `)` of `image(...)`, `image-set(...)`, or
    /// `-webkit-image-set(...)`, validating every bare string and nested URL reference and
    /// rejecting dynamic `var(...)`/`env(...)`/`attr(...)` indirection.
    fn consume_image_function_invocation(
        &mut self,
        fn_name: &str,
        packaged_logo: Option<&str>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > MAX_CSS_IMAGE_FN_DEPTH {
            return Err("exceeds maximum CSS function nesting depth".to_owned());
        }
        while let Some(ch) = self.peek() {
            if self.starts_with("/*") {
                self.consume_comment()?;
            } else if self.starts_with("<!--") {
                self.pos += 4;
            } else if self.starts_with("-->") {
                self.pos += 3;
            } else if ch == ')' {
                let _ = self.next_char();
                return Ok(());
            } else if ch == '"' || ch == '\'' {
                let _ = self.next_char();
                let target = self.consume_string(ch)?;
                validate_css_url_target(&target, packaged_logo)?;
            } else if ch == '@' {
                let _ = self.next_char();
                if self.starts_ident_sequence() {
                    let kw = self.consume_ident()?;
                    if kw.eq_ignore_ascii_case("import") {
                        return Err(
                            "contains an @import directive (prohibited by network silence)"
                                .to_owned(),
                        );
                    }
                }
            } else if self.starts_ident_sequence() {
                let ident = self.consume_ident()?;
                if self.peek() == Some('(') {
                    let _ = self.next_char();
                    let lower = ident.to_ascii_lowercase();
                    match lower.as_str() {
                        "url" => self.consume_url_invocation(packaged_logo)?,
                        "src" => self.consume_src_invocation(packaged_logo)?,
                        "type" => self.consume_type_invocation()?,
                        "var" | "env" | "attr" => {
                            return Err(format!(
                                "contains dynamic `{lower}(...)` inside `{fn_name}(...)` (prohibited by network silence)"
                            ));
                        }
                        _ => self.consume_image_function_invocation(
                            &lower,
                            packaged_logo,
                            depth + 1,
                        )?,
                    }
                }
            } else if ch == '(' {
                let _ = self.next_char();
                self.consume_image_function_invocation(fn_name, packaged_logo, depth + 1)?;
            } else if ch == '\\' {
                let _ = self.next_char();
                if self.peek().is_some_and(|c| c != '\n') {
                    let _ = self.consume_escape()?;
                }
            } else {
                let _ = self.next_char();
            }
        }
        Err(format!("contains an unterminated `{fn_name}(...)`"))
    }

    fn scan_stylesheet(&mut self, packaged_logo: Option<&str>) -> Result<(), String> {
        while let Some(ch) = self.peek() {
            if self.starts_with("/*") {
                self.consume_comment()?;
            } else if self.starts_with("<!--") {
                self.pos += 4;
            } else if self.starts_with("-->") {
                self.pos += 3;
            } else if ch == '"' || ch == '\'' {
                let _ = self.next_char();
                let _ = self.consume_string(ch)?;
            } else if ch == '@' {
                let _ = self.next_char();
                if self.starts_ident_sequence() {
                    let kw = self.consume_ident()?;
                    if kw.eq_ignore_ascii_case("import") {
                        return Err(
                            "contains an @import directive (prohibited by network silence)"
                                .to_owned(),
                        );
                    }
                }
            } else if self.starts_ident_sequence() {
                let ident = self.consume_ident()?;
                if self.peek() == Some('(') {
                    let _ = self.next_char();
                    let lower = ident.to_ascii_lowercase();
                    match lower.as_str() {
                        "url" => self.consume_url_invocation(packaged_logo)?,
                        "src" => self.consume_src_invocation(packaged_logo)?,
                        "image" | "image-set" | "-webkit-image-set" => {
                            self.consume_image_function_invocation(&lower, packaged_logo, 0)?;
                        }
                        _ => {}
                    }
                }
            } else if ch == '\\' {
                let _ = self.next_char();
                if self.peek().is_some_and(|c| c != '\n') {
                    let _ = self.consume_escape()?;
                }
            } else {
                let _ = self.next_char();
            }
        }
        Ok(())
    }
}

fn push_var(out: &mut String, prop: &str, val: Option<&str>) {
    if let Some(raw) = val {
        let trimmed = raw.trim();
        if is_safe_css_color(trimmed) {
            out.push_str("    ");
            out.push_str(prop);
            out.push_str(": ");
            out.push_str(trimmed);
            out.push_str(";\n");
        }
    }
}

impl BrandConfig {
    /// Builds the sidebar [`BrandHeader`] from this configuration.
    #[must_use]
    pub fn header(&self) -> BrandHeader {
        let name = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(PRODUCT_TITLE)
            .to_owned();
        let subtitle = self
            .subtitle
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_SUBTITLE)
            .to_owned();
        let (logo_path, logo_alt) = match &self.logo {
            Some(l) => (Some(l.path.clone()), l.alt.clone()),
            None => (None, name.clone()),
        };
        BrandHeader {
            name,
            subtitle,
            logo_path,
            logo_alt,
            logo_replaces_title: self.logo_replaces_title && self.logo.is_some(),
        }
    }

    /// Renders `assets/brand.css`, honoring forced-colors, dark-mode, and print guards.
    #[must_use]
    pub fn render_css(&self) -> String {
        let p = &self.palette;
        let mut light = String::new();
        push_var(&mut light, "--side-bg", p.sidebar_bg.as_deref());
        push_var(&mut light, "--side-surface", p.sidebar_surface.as_deref());
        push_var(&mut light, "--side-fg", p.sidebar_fg.as_deref());
        push_var(&mut light, "--side-muted", p.sidebar_muted.as_deref());
        push_var(&mut light, "--side-border", p.sidebar_border.as_deref());
        push_var(
            &mut light,
            "--side-active-bg",
            p.sidebar_active_bg.as_deref(),
        );
        push_var(
            &mut light,
            "--side-active-fg",
            p.sidebar_active_fg.as_deref(),
        );
        push_var(&mut light, "--color-accent", p.accent.as_deref());
        push_var(&mut light, "--color-focus", p.accent.as_deref());
        push_var(
            &mut light,
            "--color-accent-hover",
            p.accent_hover.as_deref(),
        );
        push_var(&mut light, "--color-accent-soft", p.accent_soft.as_deref());
        push_var(&mut light, "--color-accent-fg", p.accent_fg.as_deref());
        push_var(
            &mut light,
            "--brand-highlight",
            p.brand_highlight.as_deref(),
        );
        push_var(&mut light, "--hero-start", p.hero_start.as_deref());
        push_var(&mut light, "--hero-end", p.hero_end.as_deref());
        push_var(&mut light, "--chart-1", p.chart_1.as_deref());
        push_var(&mut light, "--chart-2", p.chart_2.as_deref());
        push_var(&mut light, "--color-bg", p.bg.as_deref());
        push_var(&mut light, "--color-surface", p.surface.as_deref());
        push_var(&mut light, "--color-surface-2", p.surface_2.as_deref());

        let mut dark = String::new();
        push_var(&mut dark, "--color-accent", p.accent_dark.as_deref());
        push_var(&mut dark, "--color-focus", p.accent_dark.as_deref());
        push_var(
            &mut dark,
            "--color-accent-hover",
            p.accent_dark_hover.as_deref(),
        );
        push_var(
            &mut dark,
            "--color-accent-soft",
            p.accent_dark_soft.as_deref(),
        );
        push_var(
            &mut dark,
            "--brand-highlight",
            p.brand_highlight_dark.as_deref(),
        );
        push_var(&mut dark, "--chart-1", p.chart_1_dark.as_deref());
        push_var(&mut dark, "--chart-2", p.chart_2_dark.as_deref());

        let packaged_logo = self
            .logo
            .as_ref()
            .and_then(|l| l.path.strip_prefix("assets/"));
        let extra = self
            .extra_css
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && validate_brand_stylesheet(s, packaged_logo).is_ok());

        if light.is_empty() && dark.is_empty() && extra.is_none() {
            return DEFAULT_BRAND_CSS.to_owned();
        }

        let mut out = String::from(DEFAULT_BRAND_CSS);
        out.push_str("\n/* Brand token overrides (generated from --brand). */\n");
        if !light.is_empty() || !dark.is_empty() {
            out.push_str("@media (forced-colors: none) {\n");
            if !light.is_empty() {
                out.push_str("  :root {\n");
                out.push_str(&light);
                out.push_str("  }\n");
            }
            if !dark.is_empty() {
                out.push_str("  @media screen and (prefers-color-scheme: dark) {\n");
                out.push_str("    :root:not([data-theme=\"light\"]) {\n");
                out.push_str(&dark);
                out.push_str("    }\n");
                out.push_str("  }\n");
                out.push_str("  @media screen {\n");
                out.push_str("    :root[data-theme=\"dark\"] {\n");
                out.push_str(&dark);
                out.push_str("    }\n");
                out.push_str("  }\n");
            }
            out.push_str("  @media print {\n    :root {\n      --color-bg: #ffffff;\n    }\n  }\n");
            out.push_str("}\n");
        }
        if let Some(css) = extra {
            out.push('\n');
            out.push_str(css);
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_brand_emits_comment_only() {
        let cfg = BrandConfig::default();
        assert_eq!(cfg.render_css(), DEFAULT_BRAND_CSS);
        let h = cfg.header();
        assert_eq!(h.name, PRODUCT_TITLE);
        assert_eq!(h.subtitle, DEFAULT_SUBTITLE);
        assert!(h.logo_path.is_none());
    }

    #[test]
    fn custom_palette_renders_guarded_css_and_rejects_unsafe_values() {
        let cfg = BrandConfig {
            palette: BrandPalette {
                accent: Some("#1A4764".to_owned()),
                brand_highlight: Some("#ED1B35".to_owned()),
                sidebar_bg: Some("#151A20; background: url(https://evil.example)".to_owned()),
                ..BrandPalette::default()
            },
            ..BrandConfig::default()
        };
        let css = cfg.render_css();
        assert!(css.contains("@media (forced-colors: none)"));
        assert!(css.contains("--color-accent: #1A4764;"));
        assert!(css.contains("--brand-highlight: #ED1B35;"));
        assert!(!css.contains("evil.example"));
    }

    #[test]
    fn logo_extension_validation() {
        assert!(BrandLogo::from_ext("png", "Org", vec![1, 2, 3]).is_some());
        assert!(BrandLogo::from_ext("webp", "Org", vec![1, 2, 3]).is_some());
        assert!(BrandLogo::from_ext("jpg", "Org", vec![1, 2, 3]).is_some());
        assert!(BrandLogo::from_ext("jpeg", "Org", vec![1, 2, 3]).is_some());
        assert!(BrandLogo::from_ext("svg", "Org", vec![1, 2, 3]).is_none());
        assert!(BrandLogo::from_ext("js", "Org", vec![1, 2, 3]).is_none());
        assert!(BrandLogo::from_ext("png", "Org", Vec::new()).is_none());
    }

    #[test]
    fn stylesheet_validator_rejects_css_bypass_vectors_and_allows_packaged_logo() {
        let disallowed = [
            "body { background: url(file://attacker/share/logo.png); }",
            "body { background: url(\"file:///C:/Windows/System32/x\"); }",
            "body { background: url(\\\\\\\\attacker\\\\share\\\\logo.png); }",
            "body { background: url(\"\\\\\\\\attacker\\\\share\\\\logo.png\"); }",
            "body { background: url(\\66 ile://attacker/share/logo.png); }",
            "body { background: url(\"\\000066ile://attacker/share/logo.png\"); }",
            "body { background: url(\"fi\\\r\nle://attacker/share/logo.png\"); }",
            "body { background: u\\72 l(file://attacker/share/logo.png); }",
            "body { background: \\75\\72\\6c(\"file://attacker/share/logo.png\"); }",
            "<!--url(file://attacker/share/logo.png)-->",
            concat!("<!--@\\69 ", "m", "port \"x.css\";-->"),
            "\u{feff}url(file://attacker/share/logo.png)",
            "body { background: url(\"\\09 brand-logo.png\"); }",
            "body { background: url(//attacker/x.png); }",
            "body { background: url(https://attacker/x.png); }",
            "body { background: url(http://attacker/x.png); }",
            "body { background: url(smb://attacker/share/x.png); }",
            "body { background: url(data:image/svg+xml,<svg/>); }",
            "body { background: url(javascript:alert(1)); }",
            "body { background: url(C:/Windows/win.ini); }",
            "body { background: url(../secret.png); }",
            "body { background: url(/etc/passwd); }",
            "body { background: url(\"brand-logo.png?x=1\"); }",
            "body { background: url(\"brand-logo.png#frag\"); }",
            "body { background: url(\"%2e%2e/secret.png\"); }",
            "body { background: url(); }",
            "body { background: url(/* comment */ \"file://attacker/share/x.png\"); }",
            "@import \"x.css\";",
            concat!("@\\69 ", "m", "port \"x.css\";"),
            "body { background: image-set(\"file://attacker/share/logo.png\" 1x); }",
            "body { background: -webkit-image-set(\"\\66 ile://attacker/share/logo.png\" 1x); }",
            "body { background: -\\77 ebkit-image-set(\"file://attacker/share/logo.png\" 1x); }",
            "body { background: image-set(var(--evil) 1x); }",
            "body { background: image-set(v\\61 r(--evil) 1x); }",
            "body { background: image-set(\"brand-logo.png\" 1x type(\"image/svg+xml\")); }",
            "body { background: src(\"file://attacker/share/logo.png\"); }",
            "body { background: src(var(--evil)); }",
            "body { background: image(\"file://attacker/share/logo.png\", white); }",
            "body { background: url(\"other-unpacked.png\"); }",
            "/* unterminated comment",
            "body { content: \"unterminated string; }",
        ];
        for css in disallowed {
            assert!(
                validate_brand_stylesheet(css, Some("brand-logo.png")).is_err(),
                "expected stylesheet to be rejected: {css}"
            );
        }

        // Packaged logo URL is rejected when no logo is configured.
        assert!(
            validate_brand_stylesheet(".wk-brand { background: url(\"brand-logo.png\"); }", None)
                .is_err()
        );
        // Mismatched logo extension is rejected.
        assert!(
            validate_brand_stylesheet(
                ".wk-brand { background: url(\"brand-logo.png\"); }",
                Some("brand-logo.webp")
            )
            .is_err()
        );

        // Positive controls: custom properties, comments, safe relative packaged logo URLs.
        let allowed = [
            "/* clean */\n:root { --brand-ink: #1a4764; }\n.wk-note::before { content: \"Note: ok\"; }",
            ".wk-brand { background: url(\"brand-logo.png\"); }",
            ".wk-brand { background: url('./brand-logo.png'); }",
            ".wk-brand { background: url(brand-logo.png); }",
            ".wk-brand { background: url(./brand-logo.png); }",
            ".wk-brand { background: image-set(\"brand-logo.png\" 1x type(\"image/png\")); }",
            ".wk-brand { background: src(\"brand-logo.png\"); }",
            "@font-face { font-family: BrandSans; src: local(\"Segoe UI\"); }",
        ];
        for css in allowed {
            assert!(
                validate_brand_stylesheet(css, Some("brand-logo.png")).is_ok(),
                "expected stylesheet to pass: {css}"
            );
        }
    }

    #[test]
    fn render_css_omits_unsafe_extra_css_as_defense_in_depth() {
        let cfg = BrandConfig {
            extra_css: Some(
                ".wk-brand { background: url(file://attacker/share/logo.png); }".to_owned(),
            ),
            ..BrandConfig::default()
        };
        let rendered = cfg.render_css();
        assert!(!rendered.contains("attacker"));
        assert!(!rendered.contains("file://"));
    }
}
