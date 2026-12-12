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

        let extra = self
            .extra_css
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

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
}
