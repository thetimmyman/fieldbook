//! Read and admit an optional `--brand DIR` overlay (`brand.toml`, optional raster logo,
//! optional `brand.css`).
//!
//! Every brand overlay input must carry explicit public provenance (`handling = ["public"]`,
//! non-empty `source`, non-empty `licence`, and for file assets an exact SHA-256 digest binding)
//! and pass marking scans before it can enter public edition rendering or delivery.

#![expect(
    clippy::disallowed_methods,
    reason = "reads operator-supplied brand overlay files at the process boundary"
)]

use std::path::{Component, Path, PathBuf, Prefix};

use fieldbook_core::audit::{LabelId, LabelSet, Sha256};
use fieldbook_core::labels::{self, MarkingRules, PlaceFacts, PublicAct};
use fieldbook_core::policy::Policy;
use fieldbook_render::brand::{BrandConfig, BrandLogo, BrandPalette, validate_brand_stylesheet};

use crate::Outcome;
use crate::cli::{EXIT_IO, EXIT_USAGE};

/// Admission context for evaluating brand overlay inputs against active marking rules and
/// company-store policy rules.
#[derive(Debug, Clone)]
pub struct BrandAdmissionContext<'a> {
    /// Active marking rules (built-in banners plus any loaded policy `[[marking]]` rows).
    pub marking_rules: MarkingRules,
    /// Whether this machine has a company store (`overlay/`), which requires a loaded policy
    /// `[[source]]` public root act rather than self-declared provenance alone.
    pub has_company_store: bool,
    /// Loaded policy, if present.
    pub policy: Option<&'a Policy>,
}

impl BrandAdmissionContext<'_> {
    /// Default floor admission context for Home / CI with no company store and built-in markings.
    #[must_use]
    pub fn home_floor() -> Self {
        Self {
            marking_rules: MarkingRules::default(),
            has_company_store: false,
            policy: None,
        }
    }
}

/// Admission evaluation for one brand overlay input (`brand.toml`, logo asset, or stylesheet).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandInputAdmission {
    input_name: String,
    sha256: String,
    labels: LabelSet,
    issue: Option<String>,
}

impl BrandInputAdmission {
    /// Logical name of this overlay input (e.g. `"brand.toml"` or `"logo.png"`).
    #[must_use]
    pub fn input_name(&self) -> &str {
        &self.input_name
    }

    /// Lowercase SHA-256 hex digest of the exact input bytes read.
    #[must_use]
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// Effective [`LabelSet`] resolved for this input.
    #[must_use]
    pub const fn labels(&self) -> &LabelSet {
        &self.labels
    }

    /// Short opaque provenance issue when this input was not cleared for public edition delivery.
    #[must_use]
    pub fn issue(&self) -> Option<&str> {
        self.issue.as_deref()
    }
}

/// Loaded brand overlay with per-input provenance admission and combined effective [`LabelSet`].
///
/// Fields are private so callers cannot forge a public [`LabelSet`] without passing through
/// [`load_brand_dir`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedBrand {
    config: BrandConfig,
    inputs: Vec<BrandInputAdmission>,
    labels: LabelSet,
}

impl LoadedBrand {
    /// Pure [`BrandConfig`] to pass to the renderer after egress admission succeeds.
    #[must_use]
    pub const fn config(&self) -> &BrandConfig {
        &self.config
    }

    /// Per-input provenance evaluations for every overlay input read or detected.
    #[must_use]
    pub fn inputs(&self) -> &[BrandInputAdmission] {
        &self.inputs
    }

    /// Combined [`LabelSet`] (union of all overlay inputs' labels).
    #[must_use]
    pub const fn labels(&self) -> &LabelSet {
        &self.labels
    }
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ProvenanceToml {
    handling: Vec<String>,
    source: Option<String>,
    licence: Option<String>,
    policy_source: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LogoAssetToml {
    path: String,
    alt: Option<String>,
    sha256: Option<String>,
    handling: Vec<String>,
    source: Option<String>,
    licence: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct StylesheetAssetToml {
    path: String,
    sha256: Option<String>,
    handling: Vec<String>,
    source: Option<String>,
    licence: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BrandToml {
    name: Option<String>,
    subtitle: Option<String>,
    logo_replaces_title: bool,
    provenance: Option<ProvenanceToml>,
    logo: Option<LogoAssetToml>,
    stylesheet: Option<StylesheetAssetToml>,
    palette: BrandPalette,
}

fn usage_err(msg: impl Into<String>) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("error: {}\n", msg.into()),
        code: EXIT_USAGE,
    }
}

fn io_err(msg: impl Into<String>) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("error: {}\n", msg.into()),
        code: EXIT_IO,
    }
}

fn is_lower_hex_64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Returns `true` if `meta` is a symlink or (on Windows) any reparse point (junction, mount,
/// symlink) so Windows directory junctions inside a brand folder cannot escape or hit SMB.
fn is_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

/// Validates that `rel` is a clean relative path strictly inside `dir` with no symlinks or Windows
/// reparse points on any path component or on the file itself, then reads its bytes and canonical
/// path.
fn read_confined_file(
    dir: &Path,
    canonical_dir: &Path,
    rel: &str,
) -> Result<(PathBuf, Vec<u8>), Outcome> {
    if rel.is_empty()
        || rel.contains('\0')
        || rel.contains('\\')
        || rel.starts_with('/')
        || rel.ends_with('/')
    {
        return Err(usage_err(format!(
            "brand asset path `{rel}` must be a clean relative path inside the brand directory"
        )));
    }
    let rel_path = Path::new(rel);
    let mut cur = dir.to_path_buf();
    let mut component_count = 0usize;
    for comp in rel_path.components() {
        match comp {
            Component::Normal(seg) => {
                component_count += 1;
                cur.push(seg);
                let meta = std::fs::symlink_metadata(&cur)
                    .map_err(|e| io_err(format!("could not stat `{}`: {e}", cur.display())))?;
                if is_symlink_or_reparse(&meta) {
                    return Err(usage_err(format!(
                        "brand asset path `{rel}` must not traverse or target a symlink or reparse point"
                    )));
                }
            }
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => {
                return Err(usage_err(format!(
                    "brand asset path `{rel}` escapes or is not relative to the brand directory"
                )));
            }
        }
    }
    if component_count == 0 {
        return Err(usage_err("brand asset path must not be empty"));
    }
    let leaf_meta = std::fs::symlink_metadata(&cur)
        .map_err(|e| io_err(format!("could not stat `{}`: {e}", cur.display())))?;
    if !leaf_meta.file_type().is_file() {
        return Err(usage_err(format!(
            "brand asset `{rel}` must be a regular file"
        )));
    }
    let canonical = std::fs::canonicalize(&cur)
        .map_err(|e| io_err(format!("could not resolve `{}`: {e}", cur.display())))?;
    if !canonical.starts_with(canonical_dir) {
        return Err(usage_err(format!(
            "brand asset `{rel}` resolves outside the brand directory"
        )));
    }
    let bytes = std::fs::read(&canonical)
        .map_err(|e| io_err(format!("could not read `{}`: {e}", cur.display())))?;
    Ok((canonical, bytes))
}

/// Checks that a custom stylesheet contains no remote/file/non-packaged URL or `@import`
/// directive (`FB0601` / AD-12).
fn check_stylesheet_network_silence(
    path: &str,
    css: &str,
    packaged_logo_file: Option<&str>,
) -> Result<(), Outcome> {
    validate_brand_stylesheet(css, packaged_logo_file)
        .map_err(|reason| usage_err(format!("brand stylesheet `{path}` {reason}")))
}

/// Strips the exact Windows verbatim local disk prefix (`\\?\C:\...` -> `C:\...`) so canonicalized
/// Windows paths compare cleanly against configured `[[source]]` roots (`C:\...`).
/// Never strips non-local verbatim prefixes such as `\\?\UNC\...` or `\\?\GlobalRoot\...`.
fn normalize_local_disk_path(path: &Path) -> PathBuf {
    if let Some(raw) = path.to_str() {
        let bytes = raw.as_bytes();
        if bytes.len() >= 7
            && bytes[0] == b'\\'
            && bytes[1] == b'\\'
            && bytes[2] == b'?'
            && bytes[3] == b'\\'
            && bytes[4].is_ascii_alphabetic()
            && bytes[5] == b':'
            && bytes[6] == b'\\'
        {
            return PathBuf::from(&raw[4..]);
        }
    }
    path.to_path_buf()
}

/// Parses an absolute local POSIX (`/a/b`) or Windows drive (`C:\a\b`, `C:/a/b`) path into
/// `(is_windows, components)` while preserving component case for relative key extraction.
fn normalized_local_components(path: &Path) -> Option<(bool, Vec<String>)> {
    let raw = path.to_str()?;
    let bytes = raw.as_bytes();
    let (is_windows, prefix, rest) = if let Some(stripped) = raw.strip_prefix('/') {
        (false, "/".to_owned(), stripped)
    } else if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        let drive = format!("{}:", bytes[0].to_ascii_lowercase() as char);
        (true, drive, &raw[3..])
    } else {
        return None;
    };

    let mut comps = vec![prefix];
    let iter: Vec<&str> = if is_windows {
        rest.split(['/', '\\']).collect()
    } else {
        rest.split('/').collect()
    };
    for seg in iter {
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." {
            return None;
        }
        comps.push(seg.to_owned());
    }
    Some((is_windows, comps))
}

/// Returns the `/`-separated key of `file` relative to `root` when `file` lies under `root`
/// on whole path components (case-folded on Windows drive paths, case-preserved for the returned
/// relative key so `[[source.rule]]` prefixes remain case-sensitive per policy spec).
fn relative_key_under_root(file: &Path, root: &Path) -> Option<String> {
    let (file_win, file_comps) = normalized_local_components(file)?;
    let (root_win, root_comps) = normalized_local_components(root)?;
    if file_win != root_win || file_comps.len() < root_comps.len() {
        return None;
    }
    let matches = file_comps.iter().zip(root_comps.iter()).all(|(f, r)| {
        if file_win {
            f.eq_ignore_ascii_case(r)
        } else {
            f == r
        }
    });
    if !matches {
        return None;
    }
    Some(file_comps[root_comps.len()..].join("/"))
}

/// Resolves policy `[[source]]` labels for `canonical_file` when a policy source row governs the
/// brand directory (required when `ctx.has_company_store` is true).
fn resolve_policy_source_labels(
    canonical_dir: &Path,
    canonical_file: &Path,
    policy_source_id: Option<&str>,
    ctx: &BrandAdmissionContext<'_>,
    place_fn: &impl Fn(&Path) -> PlaceFacts,
) -> Option<LabelSet> {
    let policy = ctx.policy?;
    let sys_id = policy_source_id.map(str::trim).filter(|s| !s.is_empty())?;
    let row = policy.source(sys_id)?;
    if row.root == "drop" {
        return None;
    }
    let raw_root = Path::new(&row.root);
    reject_remote_brand_root(raw_root).ok()?;
    check_local_brand_place(raw_root, place_fn).ok()?;
    let norm_root = match std::fs::canonicalize(raw_root) {
        Ok(canon) => {
            reject_remote_brand_root(&canon).ok()?;
            check_local_brand_place(&canon, place_fn).ok()?;
            normalize_local_disk_path(&canon)
        }
        Err(_) => normalize_local_disk_path(raw_root),
    };
    let norm_dir = normalize_local_disk_path(canonical_dir);
    let norm_file = normalize_local_disk_path(canonical_file);
    let _act = PublicAct::source_row(&norm_dir, &norm_root)?;
    let rel_slash = relative_key_under_root(&norm_file, &norm_root)?;
    let mut labels = row.default.clone();
    for rule in &row.rules {
        if rel_slash.starts_with(&rule.prefix) {
            labels = labels.union(&rule.labels);
        }
    }
    Some(labels)
}

#[expect(
    clippy::too_many_arguments,
    reason = "evaluates one overlay input against provenance, digest, marking, and company-store policy rules"
)]
fn evaluate_input_admission(
    input_name: &str,
    canonical_file: &Path,
    canonical_dir: &Path,
    bytes: &[u8],
    text_for_markings: &str,
    handling: &[String],
    source: Option<&str>,
    licence: Option<&str>,
    expected_sha256: Option<Option<&str>>,
    policy_source_id: Option<&str>,
    ctx: &BrandAdmissionContext<'_>,
    place_fn: &impl Fn(&Path) -> PlaceFacts,
) -> Result<BrandInputAdmission, Outcome> {
    let actual_sha = Sha256::digest(bytes).as_str().to_owned();
    let mut issues = Vec::new();

    let mut labels = if handling.is_empty() {
        issues.push("missing `handling = [\"public\"]`");
        LabelSet::unlabelled()
    } else {
        let mut parsed_ids = Vec::with_capacity(handling.len());
        for raw in handling {
            let id = LabelId::parse(raw.trim()).map_err(|e| {
                usage_err(format!(
                    "brand overlay input `{input_name}` has invalid handling label `{raw}`: {e}"
                ))
            })?;
            parsed_ids.push(id);
        }
        LabelSet::from_ids(parsed_ids)
    };

    if source.map(str::trim).filter(|s| !s.is_empty()).is_none() {
        issues.push("missing public provenance `source`");
        labels = labels.union(&LabelSet::unlabelled());
    }
    if licence.map(str::trim).filter(|s| !s.is_empty()).is_none() {
        issues.push("missing redistribution `licence`");
        labels = labels.union(&LabelSet::unlabelled());
    }

    if let Some(sha_opt) = expected_sha256 {
        match sha_opt.map(str::trim) {
            Some(declared) if is_lower_hex_64(declared) && declared == actual_sha => {}
            Some(_) => {
                issues.push("`sha256` does not match file bytes");
                labels = labels.union(&LabelSet::unlabelled());
            }
            None => {
                issues.push("missing `sha256` digest binding");
                labels = labels.union(&LabelSet::unlabelled());
            }
        }
    }

    if ctx.has_company_store {
        match resolve_policy_source_labels(
            canonical_dir,
            canonical_file,
            policy_source_id,
            ctx,
            place_fn,
        ) {
            Some(src_labels) => {
                if !src_labels.is_public() {
                    issues.push("policy `[[source]]` row does not admit public redistribution");
                }
                labels = labels.union(&src_labels);
            }
            None => {
                issues.push(
                    "company-store build requires a loaded policy `[[source]]` public root act",
                );
                labels = labels.union(&LabelSet::unlabelled());
            }
        }
    } else if let Some(src_labels) = resolve_policy_source_labels(
        canonical_dir,
        canonical_file,
        policy_source_id,
        ctx,
        place_fn,
    ) {
        labels = labels.union(&src_labels);
    }

    if let Some(found) = labels::markings_in(text_for_markings, &ctx.marking_rules) {
        issues.push("contains classification marking");
        labels = labels.union(&found);
    }

    let issue = if issues.is_empty() {
        None
    } else {
        Some(issues.join("; "))
    };

    Ok(BrandInputAdmission {
        input_name: input_name.to_owned(),
        sha256: actual_sha,
        labels,
        issue,
    })
}

/// Enforces OS placement facts (`DRIVE_REMOTE` mapped drives, intermediate reparse points, and
/// cloud sync roots) before any filesystem metadata or file-open call.
fn check_local_brand_place(
    path: &Path,
    place_fn: &impl Fn(&Path) -> PlaceFacts,
) -> Result<(), Outcome> {
    let facts = place_fn(path);
    if facts.network || facts.reparse || facts.sync_root {
        let mut reasons = Vec::new();
        if facts.network {
            reasons.push("network/remote drive or share");
        }
        if facts.reparse {
            reasons.push("reparse point or symlinked ancestor");
        }
        if facts.sync_root {
            reasons.push("cloud sync root");
        }
        return Err(usage_err(format!(
            "brand directory `{}` must be a local filesystem path ({} refused)",
            path.display(),
            reasons.join(", ")
        )));
    }
    Ok(())
}

/// Rejects Windows UNC, verbatim-UNC, device-namespace, NT `\??\`, mixed-slash remote roots,
/// drive-relative roots, and URI schemes (`file://`, `smb://`, `https://`, etc.) BEFORE any
/// filesystem syscall so `--brand` / `FIELDBOOK_BRAND_DIR` cannot trigger outbound SMB
/// authentication on Windows.
fn reject_remote_brand_root(path: &Path) -> Result<(), Outcome> {
    let mut saw_disk_prefix = false;
    let mut saw_root_dir = false;
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) => saw_disk_prefix = true,
                Prefix::UNC(..)
                | Prefix::VerbatimUNC(..)
                | Prefix::DeviceNS(..)
                | Prefix::Verbatim(_) => {
                    return Err(usage_err(format!(
                        "brand directory `{}` must be a local filesystem path (network/remote UNC and device roots are refused)",
                        path.display()
                    )));
                }
            },
            Component::RootDir => saw_root_dir = true,
            _ => {}
        }
    }
    if saw_disk_prefix && !saw_root_dir {
        return Err(usage_err(format!(
            "brand directory `{}` must be an absolute local filesystem path (drive-relative paths are refused)",
            path.display()
        )));
    }

    let raw = path.to_string_lossy();
    let trimmed = raw.trim_start();
    if trimmed.is_empty() {
        return Err(usage_err("brand directory path must not be empty"));
    }

    // Refuse URI schemes such as `file://`, `smb://`, `http://`, `https://`, or `file:/...`.
    // Single-letter ASCII prefixes (`C:\...`, `D:/...`) are Windows drive roots, not URI schemes.
    if let Some((scheme, _rest)) = trimmed.split_once(':')
        && scheme.len() >= 2
        && scheme.as_bytes()[0].is_ascii_alphabetic()
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return Err(usage_err(format!(
            "brand directory `{}` must be a local filesystem path (network/remote URI schemes are refused)",
            path.display()
        )));
    }
    if trimmed.contains("://") {
        return Err(usage_err(format!(
            "brand directory `{}` must be a local filesystem path (network/remote URI schemes are refused)",
            path.display()
        )));
    }

    let bytes = trimmed.as_bytes();
    let is_sep = |b: u8| b == b'/' || b == b'\\';

    // Refuse NT object-manager prefix `\??\...` / `/??/...`.
    if bytes.len() >= 4
        && is_sep(bytes[0])
        && bytes[1] == b'?'
        && bytes[2] == b'?'
        && is_sep(bytes[3])
    {
        return Err(usage_err(format!(
            "brand directory `{}` must be a local filesystem path (network/remote NT device paths are refused)",
            path.display()
        )));
    }

    // Refuse any double-separator root (`\\server\share`, `//server/share`, `/\...`, `\/...`,
    // `\\.\...`, `\\?\UNC\...`, `\\?\GlobalRoot\...`), permitting ONLY exact Windows verbatim
    // local disk roots `\\?\<Drive>:\...` (produced by `std::fs::canonicalize` on Windows).
    if bytes.len() >= 2 && is_sep(bytes[0]) && is_sep(bytes[1]) {
        let is_verbatim_local_disk = bytes.len() >= 7
            && bytes[0] == b'\\'
            && bytes[1] == b'\\'
            && bytes[2] == b'?'
            && bytes[3] == b'\\'
            && bytes[4].is_ascii_alphabetic()
            && bytes[5] == b':'
            && bytes[6] == b'\\';
        if !is_verbatim_local_disk {
            return Err(usage_err(format!(
                "brand directory `{}` must be a local filesystem path (network/remote UNC and device roots are refused)",
                path.display()
            )));
        }
    }

    Ok(())
}

/// Loads a [`LoadedBrand`] from `dir` (`brand.toml`, optional raster logo, optional stylesheet)
/// and evaluates explicit public provenance and markings for every overlay input.
///
/// # Errors
///
/// Returns an [`Outcome`] with `EXIT_USAGE` or `EXIT_IO` if `dir` or `brand.toml` is missing,
/// symlinked, remote/UNC, malformed, or references an invalid/unsafe asset path, unsupported logo
/// type, or remote URL.
pub fn load_brand_dir(dir: &Path, ctx: &BrandAdmissionContext<'_>) -> Result<LoadedBrand, Outcome> {
    load_brand_dir_with_place(dir, ctx, crate::io::win::place)
}

/// Loads a [`LoadedBrand`] from `dir` using `place_fn` to enforce OS placement boundaries
/// (`DRIVE_REMOTE` mapped drives, intermediate reparse points, and cloud sync roots) BEFORE the
/// first filesystem metadata or open call.
///
/// # Errors
///
/// Returns an [`Outcome`] with `EXIT_USAGE` or `EXIT_IO` if `dir` or `brand.toml` is missing,
/// symlinked, remote/UNC, on a remote drive/reparse point/sync root, malformed, or references an
/// invalid/unsafe asset path, unsupported logo type, or remote URL.
pub fn load_brand_dir_with_place(
    dir: &Path,
    ctx: &BrandAdmissionContext<'_>,
    place_fn: impl Fn(&Path) -> PlaceFacts,
) -> Result<LoadedBrand, Outcome> {
    reject_remote_brand_root(dir)?;
    let abs_dir = if dir.is_relative() {
        let cwd = std::env::current_dir().map_err(|e| {
            io_err(format!(
                "could not resolve current directory for brand path `{}`: {e}",
                dir.display()
            ))
        })?;
        reject_remote_brand_root(&cwd)?;
        let joined = cwd.join(dir);
        reject_remote_brand_root(&joined)?;
        joined
    } else {
        dir.to_path_buf()
    };
    check_local_brand_place(&abs_dir, &place_fn)?;

    let dir_meta = std::fs::symlink_metadata(dir).map_err(|_| {
        usage_err(format!(
            "brand directory `{}` does not exist",
            dir.display()
        ))
    })?;
    if is_symlink_or_reparse(&dir_meta) {
        return Err(usage_err(format!(
            "brand directory `{}` must not be a symlink or reparse point",
            dir.display()
        )));
    }
    if !dir_meta.is_dir() {
        return Err(usage_err(format!(
            "brand directory `{}` is not a directory",
            dir.display()
        )));
    }
    let canonical_dir = std::fs::canonicalize(dir).map_err(|e| {
        io_err(format!(
            "could not resolve brand directory `{}`: {e}",
            dir.display()
        ))
    })?;
    reject_remote_brand_root(&canonical_dir)?;
    check_local_brand_place(&canonical_dir, &place_fn)?;

    let toml_path = dir.join("brand.toml");
    let toml_meta = std::fs::symlink_metadata(&toml_path).map_err(|_| {
        usage_err(format!(
            "brand directory `{}` is missing required `brand.toml` provenance manifest",
            dir.display()
        ))
    })?;
    if is_symlink_or_reparse(&toml_meta) || !toml_meta.file_type().is_file() {
        return Err(usage_err(format!(
            "`{}` must be a regular file (not a symlink or reparse point)",
            toml_path.display()
        )));
    }
    let (canonical_toml, toml_bytes) = read_confined_file(dir, &canonical_dir, "brand.toml")?;
    let toml_text = std::str::from_utf8(&toml_bytes)
        .map_err(|e| usage_err(format!("`{}` is not valid UTF-8: {e}", toml_path.display())))?;
    let parsed: BrandToml = toml::from_str(toml_text)
        .map_err(|e| usage_err(format!("invalid `{}`: {e}", toml_path.display())))?;

    let policy_source_id = parsed
        .provenance
        .as_ref()
        .and_then(|p| p.policy_source.as_deref());

    let mut inputs = Vec::new();
    let manifest_admission = match &parsed.provenance {
        Some(prov) => evaluate_input_admission(
            "brand.toml",
            &canonical_toml,
            &canonical_dir,
            &toml_bytes,
            toml_text,
            &prov.handling,
            prov.source.as_deref(),
            prov.licence.as_deref(),
            None,
            policy_source_id,
            ctx,
            &place_fn,
        )?,
        None => {
            let mut labels = LabelSet::unlabelled();
            if let Some(found) = labels::markings_in(toml_text, &ctx.marking_rules) {
                labels = labels.union(&found);
            }
            BrandInputAdmission {
                input_name: "brand.toml".to_owned(),
                sha256: Sha256::digest(&toml_bytes).as_str().to_owned(),
                labels,
                issue: Some("missing `[provenance]` declaration".to_owned()),
            }
        }
    };
    inputs.push(manifest_admission);

    let logo = if let Some(logo_spec) = &parsed.logo {
        let (canonical_logo, bytes) = read_confined_file(dir, &canonical_dir, &logo_spec.path)?;
        let ext = Path::new(&logo_spec.path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        let alt = logo_spec
            .alt
            .clone()
            .or_else(|| parsed.name.clone())
            .unwrap_or_else(|| "Brand logo".to_owned());
        let logo_text_lossy = String::from_utf8_lossy(&bytes);
        let logo_admission = evaluate_input_admission(
            &logo_spec.path,
            &canonical_logo,
            &canonical_dir,
            &bytes,
            &logo_text_lossy,
            &logo_spec.handling,
            logo_spec.source.as_deref(),
            logo_spec.licence.as_deref(),
            Some(logo_spec.sha256.as_deref()),
            policy_source_id,
            ctx,
            &place_fn,
        )?;
        let Some(logo) = BrandLogo::from_ext(ext, alt, bytes) else {
            return Err(usage_err(format!(
                "unsupported or empty brand logo `{}` (use png, webp, jpg or jpeg)",
                logo_spec.path
            )));
        };
        inputs.push(logo_admission);
        Some(logo)
    } else {
        None
    };

    let extra_css = if let Some(css_spec) = &parsed.stylesheet {
        let (canonical_css, bytes) = read_confined_file(dir, &canonical_dir, &css_spec.path)?;
        let css_text = String::from_utf8(bytes.clone()).map_err(|e| {
            usage_err(format!(
                "brand stylesheet `{}` is not valid UTF-8: {e}",
                css_spec.path
            ))
        })?;
        let packaged_logo_file = logo.as_ref().and_then(|l| l.path.strip_prefix("assets/"));
        check_stylesheet_network_silence(&css_spec.path, &css_text, packaged_logo_file)?;
        let css_admission = evaluate_input_admission(
            &css_spec.path,
            &canonical_css,
            &canonical_dir,
            &bytes,
            &css_text,
            &css_spec.handling,
            css_spec.source.as_deref(),
            css_spec.licence.as_deref(),
            Some(css_spec.sha256.as_deref()),
            policy_source_id,
            ctx,
            &place_fn,
        )?;
        inputs.push(css_admission);
        Some(css_text)
    } else {
        // Refuse an undeclared `brand.css` sitting beside `brand.toml` rather than silently
        // including or silently ignoring an uncleared stylesheet.
        let stray_css = dir.join("brand.css");
        if std::fs::symlink_metadata(&stray_css).is_ok() {
            inputs.push(BrandInputAdmission {
                input_name: "brand.css".to_owned(),
                sha256: String::new(),
                labels: LabelSet::unlabelled(),
                issue: Some(
                    "present in brand directory without a `[stylesheet]` provenance declaration"
                        .to_owned(),
                ),
            });
        }
        None
    };

    let mut combined = inputs
        .first()
        .map_or_else(LabelSet::unlabelled, |first| first.labels.clone());
    for input in inputs.iter().skip(1) {
        combined = combined.union(&input.labels);
    }

    Ok(LoadedBrand {
        config: BrandConfig {
            name: parsed.name,
            subtitle: parsed.subtitle,
            logo_replaces_title: parsed.logo_replaces_title,
            palette: parsed.palette,
            extra_css,
            logo,
        },
        inputs,
        labels: combined,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fieldbook_core::policy::Policy;

    fn local_place(_: &Path) -> PlaceFacts {
        PlaceFacts::local()
    }

    #[test]
    fn windows_verbatim_disk_brand_matches_configured_drive_policy_source_root() {
        let policy = Policy::parse(
            "policy_schema = 1\nrevision = 1\n\n[[source]]\nid = \"pub-brand\"\nroot = 'C:\\public'\ndefault = [\"public\"]\n",
            None,
        )
        .unwrap_or_else(|e| panic!("parse policy: {e}"));
        let ctx = BrandAdmissionContext {
            marking_rules: MarkingRules::default(),
            has_company_store: true,
            policy: Some(&policy),
        };
        let labels = resolve_policy_source_labels(
            Path::new(r"\\?\C:\public\brand"),
            Path::new(r"\\?\C:\public\brand\brand.toml"),
            Some("pub-brand"),
            &ctx,
            &local_place,
        );
        assert!(
            labels.as_ref().is_some_and(LabelSet::is_public),
            "verbatim Windows disk path under C:\\public must match configured policy root, got: {labels:?}"
        );

        let outside = resolve_policy_source_labels(
            Path::new(r"\\?\C:\public-other\brand"),
            Path::new(r"\\?\C:\public-other\brand\brand.toml"),
            Some("pub-brand"),
            &ctx,
            &local_place,
        );
        assert!(
            outside.is_none(),
            "sibling folder outside C:\\public must not match policy source root, got: {outside:?}"
        );

        let unc = resolve_policy_source_labels(
            Path::new(r"\\?\UNC\server\share\public\brand"),
            Path::new(r"\\?\UNC\server\share\public\brand\brand.toml"),
            Some("pub-brand"),
            &ctx,
            &local_place,
        );
        assert!(
            unc.is_none(),
            "verbatim UNC path must never normalize to a local drive policy root, got: {unc:?}"
        );
    }

    #[test]
    fn windows_verbatim_disk_brand_applies_source_prefix_rules_with_case_and_slash_variants() {
        let policy = Policy::parse(
            concat!(
                "policy_schema = 1\n",
                "revision = 1\n\n",
                "[[label]]\n",
                "id = \"co-0001\"\n",
                "title = \"Internal\"\n\n",
                "[[source]]\n",
                "id = \"pub-brand\"\n",
                "root = 'C:/Public'\n",
                "default = [\"public\"]\n\n",
                "[[source.rule]]\n",
                "prefix = \"Brand/Restricted/\"\n",
                "labels = [\"co-0001\"]\n",
            ),
            None,
        )
        .unwrap_or_else(|e| panic!("parse policy: {e}"));
        let ctx = BrandAdmissionContext {
            marking_rules: MarkingRules::default(),
            has_company_store: true,
            policy: Some(&policy),
        };

        let public_file = resolve_policy_source_labels(
            Path::new(r"\\?\C:\public\Brand"),
            Path::new(r"\\?\C:\public\Brand\brand.toml"),
            Some("pub-brand"),
            &ctx,
            &local_place,
        );
        assert!(
            public_file.as_ref().is_some_and(LabelSet::is_public),
            "ordinary file under Brand/ should inherit public default, got: {public_file:?}"
        );

        let restricted_file = resolve_policy_source_labels(
            Path::new(r"\\?\C:\public\Brand"),
            Path::new(r"\\?\C:\public\Brand\Restricted\extra.css"),
            Some("pub-brand"),
            &ctx,
            &local_place,
        );
        assert!(
            restricted_file.as_ref().is_some_and(|l| !l.is_public()),
            "[[source.rule]] prefix must still fire on verbatim Windows path with root case/slash variants, got: {restricted_file:?}"
        );
    }

    #[test]
    fn unc_and_remote_drive_policy_source_roots_are_rejected_before_admission() {
        let unc_policy = Policy::parse(
            "policy_schema = 1\nrevision = 1\n\n[[source]]\nid = \"unc-brand\"\nroot = '\\\\server\\share\\public'\ndefault = [\"public\"]\n",
            None,
        )
        .unwrap_or_else(|e| panic!("parse policy: {e}"));
        let unc_ctx = BrandAdmissionContext {
            marking_rules: MarkingRules::default(),
            has_company_store: true,
            policy: Some(&unc_policy),
        };
        let labels = resolve_policy_source_labels(
            Path::new(r"\\server\share\public\brand"),
            Path::new(r"\\server\share\public\brand\brand.toml"),
            Some("unc-brand"),
            &unc_ctx,
            &local_place,
        );
        assert!(
            labels.is_none(),
            "UNC policy source root must be refused for brand admission"
        );

        let drive_policy = Policy::parse(
            "policy_schema = 1\nrevision = 1\n\n[[source]]\nid = \"mapped-brand\"\nroot = 'Z:\\public'\ndefault = [\"public\"]\n",
            None,
        )
        .unwrap_or_else(|e| panic!("parse policy: {e}"));
        let drive_ctx = BrandAdmissionContext {
            marking_rules: MarkingRules::default(),
            has_company_store: true,
            policy: Some(&drive_policy),
        };
        let remote_drive_place = |_: &Path| PlaceFacts {
            reparse: false,
            sync_root: false,
            network: true,
        };
        let mapped = resolve_policy_source_labels(
            Path::new(r"Z:\public\brand"),
            Path::new(r"Z:\public\brand\brand.toml"),
            Some("mapped-brand"),
            &drive_ctx,
            &remote_drive_place,
        );
        assert!(
            mapped.is_none(),
            "DRIVE_REMOTE policy source root must be refused before canonicalize/admission"
        );
    }
}
