//! Read an optional `--brand DIR` overlay (`brand.toml`, optional logo, optional `brand.css`).

#![expect(
    clippy::disallowed_methods,
    reason = "reads operator-supplied brand overlay files at the process boundary"
)]

use std::path::Path;

use fieldbook_render::brand::{BrandConfig, BrandLogo, BrandPalette};

use crate::Outcome;
use crate::cli::{EXIT_IO, EXIT_USAGE};

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct BrandToml {
    name: Option<String>,
    subtitle: Option<String>,
    logo: Option<String>,
    logo_alt: Option<String>,
    logo_replaces_title: bool,
    palette: BrandPalette,
}

/// Loads a [`BrandConfig`] from `dir` (`brand.toml`, optional logo file, optional `brand.css`).
///
/// # Errors
///
/// Returns an [`Outcome`] with `EXIT_USAGE` or `EXIT_IO` if `dir` or its referenced files cannot
/// be read or parsed.
pub fn load_brand_dir(dir: &Path) -> Result<BrandConfig, Outcome> {
    if !dir.is_dir() {
        return Err(Outcome {
            stdout: String::new(),
            stderr: format!(
                "error: brand directory `{}` does not exist\n",
                dir.display()
            ),
            code: EXIT_USAGE,
        });
    }
    let toml_path = dir.join("brand.toml");
    let parsed: BrandToml = if toml_path.is_file() {
        let text = std::fs::read_to_string(&toml_path).map_err(|e| Outcome {
            stdout: String::new(),
            stderr: format!("error: could not read `{}`: {e}\n", toml_path.display()),
            code: EXIT_IO,
        })?;
        toml::from_str(&text).map_err(|e| Outcome {
            stdout: String::new(),
            stderr: format!("error: invalid `{}`: {e}\n", toml_path.display()),
            code: EXIT_USAGE,
        })?
    } else {
        BrandToml::default()
    };

    let logo = if let Some(rel) = parsed.logo.as_deref() {
        let logo_path = dir.join(rel);
        let ext = logo_path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let bytes = std::fs::read(&logo_path).map_err(|e| Outcome {
            stdout: String::new(),
            stderr: format!(
                "error: could not read brand logo `{}`: {e}\n",
                logo_path.display()
            ),
            code: EXIT_IO,
        })?;
        let alt = parsed
            .logo_alt
            .clone()
            .or_else(|| parsed.name.clone())
            .unwrap_or_else(|| "Brand logo".to_owned());
        let Some(logo) = BrandLogo::from_ext(ext, alt, bytes) else {
            return Err(Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error: unsupported or empty brand logo `{}` (use svg, png, webp, jpg or jpeg)\n",
                    logo_path.display()
                ),
                code: EXIT_USAGE,
            });
        };
        Some(logo)
    } else {
        None
    };

    let css_path = dir.join("brand.css");
    let extra_css = if css_path.is_file() {
        Some(std::fs::read_to_string(&css_path).map_err(|e| Outcome {
            stdout: String::new(),
            stderr: format!("error: could not read `{}`: {e}\n", css_path.display()),
            code: EXIT_IO,
        })?)
    } else {
        None
    };

    Ok(BrandConfig {
        name: parsed.name,
        subtitle: parsed.subtitle,
        logo_replaces_title: parsed.logo_replaces_title,
        palette: parsed.palette,
        extra_css,
        logo,
    })
}
