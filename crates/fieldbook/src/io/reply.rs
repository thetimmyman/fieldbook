//! Reply file/stdin reader and ask-sidecar (`handoff/H-nnnn.ask.toml`) I/O
//! (`model-handoff-ask` steps 4 and 9).
//!
//! **Responsibility.** Reads a pasted assistant reply as UTF-8 from either a file path or `-`
//! (standard input), refusing directories and non-UTF-8 bytes; reads and writes the strict
//! `ask_version = 1` sidecar file beside a Handoff ticket so `ask --resume` restores the original
//! question, scope, area, optional question-log id, request labels, and store-qualified
//! provenance.
//!
//! **Rules.** Never touches the clipboard and has no other reply input source. Every state write
//! runs under a store lease and an audited journal scope.

#![expect(
    clippy::disallowed_types,
    reason = "io::reply reads reply files or standard input at the process boundary"
)]

use std::collections::BTreeSet;
use std::fmt;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use fieldbook_core::asked::AskedId;
use fieldbook_core::assist::Scope;
use fieldbook_core::audit::{RefuseAbout, Sha256, Via, Word};
use fieldbook_core::labels::{self, ItemRef, LabelId, LabelSet, StoreId, UNLABELLED};
use fieldbook_core::ports::HandoffId;
use serde::{Deserialize, Serialize};

use crate::World;
use crate::cli::{EXIT_IO, EXIT_USAGE};
use crate::io::WorldError;
use crate::io::journal::Journal;

/// Read cap larger than the 65,536-byte Handoff reply limit so oversized replies reach the gate
/// and report `FB0919` cleanly without unbounded memory allocation.
pub const MAX_REPLY_READ_BYTES: usize = 1024 * 1024;

/// Failure reading a pasted reply from a file or standard input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyError {
    /// The supplied path is a folder rather than a regular file.
    IsDirectory(PathBuf),
    /// The supplied path does not exist.
    NotFound(PathBuf),
    /// The bytes read were not valid UTF-8 (usage error, exit 2, never `FB0916`).
    NotUtf8(String),
    /// An operating-system I/O error prevented reading.
    Io(String),
}

impl ReplyError {
    /// Returns the CLI exit code for this error (2 for usage/invalid UTF-8/folder/missing, 3 for I/O).
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::IsDirectory(_) | Self::NotFound(_) | Self::NotUtf8(_) => EXIT_USAGE,
            Self::Io(_) => EXIT_IO,
        }
    }
}

impl fmt::Display for ReplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsDirectory(path) => {
                write!(f, "reply path is a folder, not a file: {}", path.display())
            }
            Self::NotFound(path) => write!(f, "reply file not found: {}", path.display()),
            Self::NotUtf8(source) => write!(f, "reply `{source}` is not valid UTF-8"),
            Self::Io(msg) => write!(f, "cannot read reply: {msg}"),
        }
    }
}

impl std::error::Error for ReplyError {}

/// Reads a reply as UTF-8 from `path_or_dash` (`"-"` reads standard input; any other string is a
/// file path). Refuses a folder path and non-UTF-8 bytes. Never reads the clipboard.
///
/// # Errors
///
/// Returns [`ReplyError`] when the path is a directory, missing, unreadable, or not valid UTF-8.
pub fn read_reply(path_or_dash: &str) -> Result<String, ReplyError> {
    if path_or_dash == "-" {
        let mut buf = Vec::new();
        let limit = (MAX_REPLY_READ_BYTES as u64).saturating_add(1);
        std::io::stdin()
            .take(limit)
            .read_to_end(&mut buf)
            .map_err(|err| ReplyError::Io(err.to_string()))?;
        return decode_utf8(buf, "-");
    }
    read_reply_file(Path::new(path_or_dash), path_or_dash)
}

/// Reads a reply relative to `world.cwd()` (or via `world.read_stdin` for `"-"`) so in-process
/// tests drive standard input without mutating the process stream.
///
/// # Errors
///
/// Returns [`ReplyError`] when the path is a directory, missing, unreadable, or not valid UTF-8.
pub fn read_reply_in(path_or_dash: &str, world: &dyn World) -> Result<String, ReplyError> {
    if path_or_dash == "-" {
        let buf = world
            .read_stdin(MAX_REPLY_READ_BYTES)
            .map_err(|err| ReplyError::Io(err.to_string()))?;
        return decode_utf8(buf, "-");
    }
    let path = {
        let p = PathBuf::from(path_or_dash);
        if p.is_absolute() {
            p
        } else {
            world.cwd().join(p)
        }
    };
    read_reply_file(&path, path_or_dash)
}

fn read_reply_file(path: &Path, label: &str) -> Result<String, ReplyError> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(ReplyError::NotFound(path.to_path_buf()));
        }
        Err(err) => return Err(ReplyError::Io(format!("{}: {err}", path.display()))),
    };
    if meta.is_dir() {
        return Err(ReplyError::IsDirectory(path.to_path_buf()));
    }
    let file = std::fs::File::open(path)
        .map_err(|err| ReplyError::Io(format!("{}: {err}", path.display())))?;
    let mut buf = Vec::new();
    let limit = (MAX_REPLY_READ_BYTES as u64).saturating_add(1);
    file.take(limit)
        .read_to_end(&mut buf)
        .map_err(|err| ReplyError::Io(format!("{}: {err}", path.display())))?;
    decode_utf8(buf, label)
}

fn decode_utf8(buf: Vec<u8>, source: &str) -> Result<String, ReplyError> {
    let truncated = buf.len() > MAX_REPLY_READ_BYTES;
    match String::from_utf8(buf) {
        Ok(text) => Ok(text),
        Err(err) => {
            let utf8_err = err.utf8_error();
            if truncated && utf8_err.error_len().is_none() {
                let valid = utf8_err.valid_up_to();
                let mut bytes = err.into_bytes();
                bytes.truncate(valid);
                String::from_utf8(bytes).map_err(|_| ReplyError::NotUtf8(source.to_owned()))
            } else {
                Err(ReplyError::NotUtf8(source.to_owned()))
            }
        }
    }
}

// --- Ask sidecar (`handoff/H-nnnn.ask.toml`) -----------------------------------------------------

/// Strict `ask_version = 1` metadata written beside a Handoff ticket (`handoff/H-nnnn.ask.toml`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskSidecar {
    /// Optional question-log row id (`A-nnnn`), omitted when logging was skipped or failed.
    pub asked: Option<AskedId>,
    /// Original owner question text.
    pub question: String,
    /// Selection scope fixed when the pack was built.
    pub scope: Scope,
    /// Optional area code resolved for `--note`.
    pub area: Option<String>,
    /// Complete sorted request labels of the outbound pack.
    pub request_labels: LabelSet,
    /// Sorted, store-qualified input references of the outbound pack.
    pub provenance: Vec<ItemRef>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AskSidecarToml {
    ask_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asked: Option<String>,
    question: String,
    scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    area: Option<String>,
    request_labels: Vec<String>,
    provenance: Vec<ProvenanceEntryToml>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProvenanceEntryToml {
    store: String,
    id: String,
}

impl AskSidecar {
    /// Serializes this sidecar into canonical `ask_version = 1` TOML.
    ///
    /// # Errors
    ///
    /// Returns an error message when serialization fails or `request_labels` is empty/unlabelled.
    pub fn to_toml(&self) -> Result<String, String> {
        if self.question.is_empty() {
            return Err("sidecar question must not be empty".to_owned());
        }
        if self.request_labels.ids().is_empty() || self.request_labels.contains(&UNLABELLED) {
            return Err("sidecar request_labels must be non-empty and labelled".to_owned());
        }
        let sorted_prov: Vec<ItemRef> = self
            .provenance
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let file = AskSidecarToml {
            ask_version: 1,
            asked: self.asked.map(|id| id.to_string()),
            question: self.question.clone(),
            scope: self.scope.to_string(),
            area: self.area.clone(),
            request_labels: self
                .request_labels
                .ids()
                .iter()
                .map(|id| id.as_str().to_owned())
                .collect(),
            provenance: sorted_prov
                .into_iter()
                .map(|item| ProvenanceEntryToml {
                    store: item.store.as_str().to_owned(),
                    id: item.id,
                })
                .collect(),
        };
        toml::to_string(&file).map_err(|err| format!("cannot serialize ask sidecar: {err}"))
    }

    /// Parses strict `ask_version = 1` TOML bytes.
    ///
    /// # Errors
    ///
    /// Returns an error message on invalid UTF-8, schema mismatch, missing keys, or invalid values.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text =
            std::str::from_utf8(bytes).map_err(|_| "ask sidecar is not valid UTF-8".to_owned())?;
        let raw: AskSidecarToml =
            toml::from_str(text).map_err(|err| format!("malformed ask sidecar: {err}"))?;
        if raw.ask_version != 1 {
            return Err(format!("unsupported ask_version {}", raw.ask_version));
        }
        if raw.question.is_empty() {
            return Err("ask sidecar question must not be empty".to_owned());
        }
        let asked = match raw.asked {
            Some(ref s) => {
                Some(AskedId::parse(s).map_err(|err| format!("malformed asked id: {err}"))?)
            }
            None => None,
        };
        let scope = Scope::parse(&raw.scope)
            .map_err(|err| format!("malformed ask sidecar scope: {err}"))?;
        if let Some(ref area) = raw.area
            && (area.is_empty()
                || !area
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        {
            return Err(format!("malformed ask sidecar area `{area}`"));
        }
        if raw.request_labels.is_empty() {
            return Err("ask sidecar request_labels must not be empty".to_owned());
        }
        let mut label_ids = Vec::with_capacity(raw.request_labels.len());
        for s in &raw.request_labels {
            let id = LabelId::parse(s).map_err(|err| format!("malformed label `{s}`: {err}"))?;
            label_ids.push(id);
        }
        let request_labels = LabelSet::from_ids(label_ids);
        if request_labels.contains(&UNLABELLED) {
            return Err("ask sidecar request_labels must not contain unlabelled".to_owned());
        }
        let mut provenance = Vec::with_capacity(raw.provenance.len());
        for entry in &raw.provenance {
            if entry.id.is_empty() {
                return Err("ask sidecar provenance id must not be empty".to_owned());
            }
            let store = StoreId::from_root_name(&entry.store)
                .ok_or_else(|| format!("unknown provenance store `{}`", entry.store))?;
            provenance.push(ItemRef::new(store, entry.id.clone()));
        }
        provenance.sort();
        provenance.dedup();
        Ok(Self {
            asked,
            question: raw.question,
            scope,
            area: raw.area,
            request_labels,
            provenance,
        })
    }
}

/// Returns the state-folder path `handoff/H-nnnn.ask.toml` for `id`.
#[must_use]
pub fn sidecar_path(state_dir: &Path, id: HandoffId) -> PathBuf {
    state_dir.join(format!("handoff/{}.ask.toml", id.format()))
}

/// Writes `handoff/H-nnnn.ask.toml` atomically under a write lease, Git boundary check, and
/// audited journal scope.
///
/// # Errors
///
/// Returns [`WorldError`] when serialization, locking, journal opening, Git boundary enforcement
/// (`FB0415`), or atomic write fails.
pub fn write_ask_sidecar(
    world: &dyn World,
    id: HandoffId,
    sidecar: &AskSidecar,
) -> Result<PathBuf, WorldError> {
    let path = sidecar_path(world.state_dir(), id);
    let text = sidecar
        .to_toml()
        .map_err(|msg| WorldError::new(&path, msg))?;
    let lease = world.write_lease()?;
    let journal = Journal::open(world, world.state_dir(), Via::Cli)
        .map_err(|err| WorldError::new(&path, err.to_string()))?;
    let git_ctx = crate::io::root::git_context(world, &path)
        .map_err(|err| WorldError::new(&path, err.to_string()))?;
    if let Err(refusal) = labels::git_guard(&sidecar.request_labels, git_ctx) {
        let about = RefuseAbout {
            sha256: Some(Sha256::digest(text.as_bytes())),
            labels: Some(refusal.labels.clone()),
            ..RefuseAbout::default()
        };
        journal
            .refuse(Some("ask"), refusal.code, Word::new_static("git"), &about)
            .map_err(|err| WorldError::new(&path, err.to_string()))?;
        return Err(WorldError::new(
            &path,
            format!(
                "error[{}]: handoff sidecar refused by Git boundary",
                refusal.code.id()
            ),
        ));
    }
    let audited = journal
        .state_scope(&lease)
        .map_err(|err| WorldError::new(&path, err.to_string()))?;
    world.write_file(&audited, &path, text.as_bytes())?;
    Ok(path)
}

/// Reads and parses `handoff/H-nnnn.ask.toml` for `id`.
///
/// Returns `Ok(None)` when the sidecar file does not exist.
///
/// # Errors
///
/// Returns a message when the file exists but cannot be read or fails strict `ask_version = 1`
/// validation.
pub fn read_ask_sidecar(world: &dyn World, id: HandoffId) -> Result<Option<AskSidecar>, String> {
    let path = sidecar_path(world.state_dir(), id);
    let Some(bytes) = world.read_file(&path).map_err(|err| err.to_string())? else {
        return Ok(None);
    };
    AskSidecar::parse(&bytes).map(Some)
}
