//! Saved call records and Handoff packs (`model-gate` step 3).
//!
//! A call record is written only when the `state` store holds every label of the request and the
//! effective retention is on. A write that fails is a warning, never a failure of the call.
//! `resume` restores the request facts from the saved ticket, not from the caller's input.
//!
//! Every id allocation, purge and read-modify-write here happens under one exclusive store lease,
//! taken before the folder is read. Two writers that looked before they locked picked the same
//! `C-nnnn` id and the same `H-nnnn` ticket, and the second write replaced the first record.

#![expect(
    clippy::disallowed_methods,
    reason = "the call store reads and removes its own files under the state root"
)]

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fieldbook_core::audit::{Count, DestKind, EventPayload, RefuseAbout, Sha256, Via, Word};
use fieldbook_core::labels::{ItemRef, LabelId, LabelSet, StoreId, StoreRule, UNLABELLED};
use fieldbook_core::ports::{HandoffId, HandoffTicket, Template};
use fieldbook_core::schema_json::SchemaToml;

use crate::StoreLease;
use crate::World;
use crate::adapters::model::{CallRecord, CallStore, StoredTicket, TicketMeta};
use crate::io::Disk;
use crate::io::atomic;
use crate::io::journal::Journal;

/// Dynamic provider for the active `state` store admission rule.
pub type StateRuleProvider = Arc<dyn Fn() -> StoreRule + Send + Sync>;

/// A call store over the state folder of a [`Disk`].
pub struct DiskCallStore {
    disk: Disk,
    world: Option<Arc<dyn World + Send + Sync>>,
    state_rule: Option<StateRuleProvider>,
    max_pack_chars: Option<usize>,
    /// Runs once just before the store takes the write lease, as another writer that committed
    /// between an unlocked look and the lease does.
    #[cfg(any(test, feature = "test-hooks"))]
    before_write_lease: std::sync::Mutex<Option<fn(&Path)>>,
    /// Runs once just before retention picks its records and appends its `purge` audit event,
    /// after the journal has opened and acquired its state scope.
    #[cfg(any(test, feature = "test-hooks"))]
    before_purge_append: std::sync::Mutex<Option<fn(&Path)>>,
    /// Runs once after the `purge` event is appended and before the unlinks.
    #[cfg(any(test, feature = "test-hooks"))]
    before_purge_unlink: std::sync::Mutex<Option<fn(&Path)>>,
}

impl fmt::Debug for DiskCallStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DiskCallStore")
            .field("disk", &self.disk)
            .field("custom_world", &self.world.is_some())
            .field("custom_state_rule", &self.state_rule.is_some())
            .field("max_pack_chars", &self.max_pack_chars)
            .finish()
    }
}

impl Clone for DiskCallStore {
    fn clone(&self) -> Self {
        Self {
            disk: self.disk.clone(),
            world: self.world.clone(),
            state_rule: self.state_rule.clone(),
            max_pack_chars: self.max_pack_chars,
            #[cfg(any(test, feature = "test-hooks"))]
            before_write_lease: std::sync::Mutex::new(None),
            #[cfg(any(test, feature = "test-hooks"))]
            before_purge_append: std::sync::Mutex::new(None),
            #[cfg(any(test, feature = "test-hooks"))]
            before_purge_unlink: std::sync::Mutex::new(None),
        }
    }
}

impl DiskCallStore {
    /// Constructs a store over `disk` using the floor-A state store rule.
    #[must_use]
    pub const fn new(disk: Disk) -> Self {
        Self {
            disk,
            world: None,
            state_rule: None,
            max_pack_chars: None,
            #[cfg(any(test, feature = "test-hooks"))]
            before_write_lease: std::sync::Mutex::new(None),
            #[cfg(any(test, feature = "test-hooks"))]
            before_purge_append: std::sync::Mutex::new(None),
            #[cfg(any(test, feature = "test-hooks"))]
            before_purge_unlink: std::sync::Mutex::new(None),
        }
    }

    /// Constructs a store over `disk` whose `state` admission rule follows `state_rule`.
    #[must_use]
    pub fn with_state_rule_provider(disk: Disk, state_rule: StateRuleProvider) -> Self {
        Self {
            disk,
            world: None,
            state_rule: Some(state_rule),
            max_pack_chars: None,
            #[cfg(any(test, feature = "test-hooks"))]
            before_write_lease: std::sync::Mutex::new(None),
            #[cfg(any(test, feature = "test-hooks"))]
            before_purge_append: std::sync::Mutex::new(None),
            #[cfg(any(test, feature = "test-hooks"))]
            before_purge_unlink: std::sync::Mutex::new(None),
        }
    }

    /// Overrides the [`World`] passed to [`Journal::open`] (preserving a run's clock and principal).
    #[must_use]
    pub fn with_world(mut self, world: Arc<dyn World + Send + Sync>) -> Self {
        self.world = Some(world);
        self
    }

    /// Sets an optional Unicode-scalar ceiling enforced on the final serialized Handoff pack
    /// written by [`CallStore::put_pack`].
    #[must_use]
    pub const fn with_max_pack_chars(mut self, limit: Option<usize>) -> Self {
        self.max_pack_chars = limit;
        self
    }

    fn journal_world(&self) -> &dyn World {
        self.world.as_deref().unwrap_or(&self.disk)
    }

    fn current_state_rule(&self) -> StoreRule {
        self.state_rule.as_ref().map_or_else(
            || StoreRule::floor(StoreId::State, false),
            |provider| provider(),
        )
    }

    /// Run `action` once, just before the next write lease is acquired.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_before_write_lease(&self, action: fn(&Path)) {
        if let Ok(mut guard) = self.before_write_lease.lock() {
            *guard = Some(action);
        }
    }

    /// Run `action` once, just before retention appends its `purge` event to the journal.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_before_purge_append(&self, action: fn(&Path)) {
        if let Ok(mut guard) = self.before_purge_append.lock() {
            *guard = Some(action);
        }
    }

    /// Run `action` once, after the `purge` event is appended and before the records are removed.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_before_purge_unlink(&self, action: fn(&Path)) {
        if let Ok(mut guard) = self.before_purge_unlink.lock() {
            *guard = Some(action);
        }
    }

    fn state_dir(&self) -> &Path {
        self.disk.state_dir()
    }

    /// Take the one exclusive lease that covers the whole operation.
    fn lease(&self) -> Result<StoreLease, String> {
        #[cfg(any(test, feature = "test-hooks"))]
        {
            let action = self
                .before_write_lease
                .lock()
                .ok()
                .and_then(|mut g| g.take());
            if let Some(action) = action {
                action(self.state_dir());
            }
        }
        self.disk
            .write_lease()
            .map_err(|err| format!("warning: {err}"))
    }

    fn write_state_file(&self, lease: &StoreLease, rel: &str, bytes: &[u8]) -> Result<(), String> {
        let journal = Journal::open(self.journal_world(), self.state_dir(), Via::Cli)
            .map_err(|err| format!("warning: {err}"))?;
        let audited = journal
            .state_scope(lease)
            .map_err(|err| format!("warning: {err}"))?;
        atomic::write_in_root(&self.disk.roots().state, Path::new(rel), bytes, &audited)
            .map(|_| ())
            .map_err(|err| format!("warning: {err}"))
    }

    fn inspect_calls_dir(&self, record: &CallRecord) -> Result<CallsScan, String> {
        let dir = self.state_dir().join("ai/calls");
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            // No folder yet: the first call record. Any other failure must not reuse id 1.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(CallsScan {
                    max_id: 0,
                    expired: Vec::new(),
                });
            }
            Err(err) => {
                return Err(format!(
                    "warning: the call-record folder could not be read ({err})"
                ));
            }
        };
        let today = days_from_civil(record.now.date);
        let mut max_id = 0u64;
        let mut expired = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|err| {
                format!("warning: the call-record folder could not be read ({err})")
            })?;
            if let Some(name) = entry.file_name().to_str()
                && let Some(file_id) = parse_call_filename(name)
                && file_id <= MAX_CALL_ID
            {
                max_id = max_id.max(file_id);
            }
            let path = entry.path();
            if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_file())
                && let Ok(text) = std::fs::read_to_string(&path)
                && let Ok(file) = serde_json::from_str::<CallRecordFile>(&text)
            {
                if let Some(seq) = file.seq
                    && seq <= MAX_CALL_ID
                {
                    max_id = max_id.max(seq);
                }
                if let Some(written) = file.written_on.as_deref()
                    && let Ok(date) = fieldbook_core::CivilDate::parse(written)
                {
                    let age = today.saturating_sub(days_from_civil(date));
                    if age > u64::from(file.keep_days.unwrap_or(record.keep_days)) {
                        expired.push(path);
                    }
                }
            }
        }
        expired.sort();
        Ok(CallsScan { max_id, expired })
    }
}

/// The largest id read from a record folder. A name or `seq` above it is corrupt (a hand edit or a
/// damaged file); trusting it would make the next id overflow and every later `put_call` fail.
/// Such a value is ignored, so the next id follows the sane records and the corrupt file stays
/// untouched for the owner to inspect.
const MAX_CALL_ID: u64 = 1_000_000_000_000;

struct CallsScan {
    max_id: u64,
    expired: Vec<PathBuf>,
}

impl CallStore for DiskCallStore {
    fn put_call(&self, record: &CallRecord) -> Result<(), String> {
        let rule = self.current_state_rule();
        if fieldbook_core::labels::admit(&record.labels, &rule).is_err() {
            return Err(
                "warning: the call record was not written (the state store cannot hold the request's labels)"
                    .to_owned(),
            );
        }
        if record.keep_days == 0 {
            return Err("warning: the call record was not written (retention is off)".to_owned());
        }

        // One lease spans folder inspection, audit readiness, retention purge, id choice and the
        // create-only write, so no other writer can pick the same id or replace a record, and no
        // expired record is removed unless the journal accepts the purge event first. A failed
        // removal never fails the call.
        let lease = self.lease()?;
        let scan = self.inspect_calls_dir(record)?;
        let next = scan
            .max_id
            .checked_add(1)
            .ok_or_else(|| "warning: no call-record sequence number left".to_owned())?;
        let file = CallRecordFile::from_record(next, record);
        let text = serde_json::to_string_pretty(&file)
            .map_err(|_| "warning: the call record could not be serialized".to_owned())?;

        let journal = Journal::open(self.journal_world(), self.state_dir(), Via::Cli)
            .map_err(|err| format!("warning: {err}"))?;
        let audited = journal
            .state_scope(&lease)
            .map_err(|err| format!("warning: {err}"))?;
        self.purge(&journal, &scan.expired)?;

        atomic::create_in_root(
            &self.disk.roots().state,
            Path::new(&format!("ai/calls/C-{next:04}.json")),
            text.as_bytes(),
            &audited,
        )
        .map(|_| ())
        .map_err(|err| format!("warning: {err}"))
    }

    fn put_pack(&self, pack: &[u8], meta: &TicketMeta) -> Result<HandoffTicket, String> {
        // A pack holds labelled company text, so the state store must be able to hold its labels,
        // as for a call record.
        let rule = self.current_state_rule();
        if let Err(refusal) = fieldbook_core::labels::admit(&meta.labels, &rule) {
            if let Ok(journal) = Journal::open(self.journal_world(), self.state_dir(), Via::Cli) {
                let about = RefuseAbout {
                    sha256: Some(Sha256::digest(pack)),
                    labels: Some(refusal.labels.clone()),
                    dest: Some(DestKind::Handoff),
                    ..RefuseAbout::default()
                };
                let _ = journal.refuse(None, refusal.code, Word::new_static("store"), &about);
            }
            return Err(format!(
                "error[{}]: the Handoff pack was not written (the state store cannot hold the request's labels)",
                refusal.code.id()
            ));
        }
        // Enforce any configured serialized pack budget at the actual Handoff sink before writing
        // either the pack or ticket artifact.
        if let Some(limit) = self.max_pack_chars {
            let pack_chars = std::str::from_utf8(pack).map_or(pack.len(), |s| s.chars().count());
            if pack_chars > limit {
                return Err(format!(
                    "error: handoff pack exceeds pack budget of {limit} characters by {} characters",
                    pack_chars - limit
                ));
            }
        }
        // The ticket id is chosen under the same lease that writes the pack and its metadata, so
        // a second writer cannot choose it as well.
        let lease = self.lease()?;
        let id = next_handoff_id(self.state_dir())
            .ok_or_else(|| "warning: the handoff folder could not be read".to_owned())?;
        let ticket = HandoffTicket::new(id, Sha256::digest(pack));
        let name = id.format();
        let file = TicketFile {
            ticket_version: 1,
            id: name.clone(),
            pack_seq: meta.pack_seq,
            template: meta.template.clone(),
            used: false,
            labels: meta
                .labels
                .ids()
                .iter()
                .map(LabelId::as_str)
                .map(str::to_owned)
                .collect(),
            context_ids: meta.context_ids.clone(),
            inputs: meta
                .inputs
                .iter()
                .map(|item| InputFile {
                    store: item.store.as_str().to_owned(),
                    id: item.id.clone(),
                })
                .collect(),
            response_schema: meta.response_schema.clone().map(SchemaToml),
        };
        let text = toml::to_string(&file)
            .map_err(|_| "warning: the ticket could not be serialized".to_owned())?;
        let journal = Journal::open(self.journal_world(), self.state_dir(), Via::Cli)
            .map_err(|err| format!("warning: {err}"))?;
        // Enforce Git placement boundary at the shared Handoff sink before writing either
        // `handoff/H-nnnn.txt` or `handoff/H-nnnn.toml`.
        let pack_dest = self.state_dir().join(format!("handoff/{name}.txt"));
        let git_ctx = crate::io::root::git_context(self.journal_world(), &pack_dest)
            .map_err(|err| format!("warning: {err}"))?;
        if let Err(refusal) = fieldbook_core::labels::git_guard(&meta.labels, git_ctx) {
            let about = RefuseAbout {
                sha256: Some(Sha256::digest(pack)),
                labels: Some(refusal.labels.clone()),
                dest: Some(DestKind::Handoff),
                ..RefuseAbout::default()
            };
            let _ = journal.refuse(None, refusal.code, Word::new_static("git"), &about);
            return Err(format!(
                "error[{}]: handoff pack refused by Git boundary",
                refusal.code.id()
            ));
        }
        let audited = journal
            .state_scope(&lease)
            .map_err(|err| format!("warning: {err}"))?;
        atomic::create_in_root(
            &self.disk.roots().state,
            Path::new(&format!("handoff/{name}.txt")),
            pack,
            &audited,
        )
        .map_err(|err| format!("warning: {err}"))?;
        atomic::create_in_root(
            &self.disk.roots().state,
            Path::new(&format!("handoff/{name}.toml")),
            text.as_bytes(),
            &audited,
        )
        .map_err(|err| format!("warning: {err}"))?;
        Ok(ticket)
    }

    fn get_ticket(&self, id: HandoffId) -> Result<Option<StoredTicket>, String> {
        let path = self
            .state_dir()
            .join(format!("handoff/{}.toml", id.format()));
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(format!("warning: {err}")),
        };
        let file: TicketFile =
            toml::from_str(&text).map_err(|_| "warning: malformed ticket metadata".to_owned())?;
        validate_ticket_file(id, &file).map(Some)
    }

    fn mark_used(&self, id: HandoffId) -> Result<(), String> {
        // The ticket is read, verified unused, and written back under one lease, so two callers
        // cannot both consume the same ticket and concurrent metadata updates are preserved.
        let lease = self.lease()?;
        let path = self
            .state_dir()
            .join(format!("handoff/{}.toml", id.format()));
        let text = std::fs::read_to_string(&path).map_err(|err| format!("warning: {err}"))?;
        let mut file: TicketFile =
            toml::from_str(&text).map_err(|_| "warning: malformed ticket metadata".to_owned())?;
        let _ = validate_ticket_file(id, &file)?;
        if file.used {
            return Err("warning: the ticket has already been used".to_owned());
        }
        file.used = true;
        let text = toml::to_string(&file)
            .map_err(|_| "warning: the ticket could not be serialized".to_owned())?;
        self.write_state_file(
            &lease,
            &format!("handoff/{}.toml", id.format()),
            text.as_bytes(),
        )
    }

    fn release_claim(&self, id: HandoffId) -> Result<(), String> {
        // Read, verify used, and write back under one lease, as `mark_used` does.
        let lease = self.lease()?;
        let path = self
            .state_dir()
            .join(format!("handoff/{}.toml", id.format()));
        let text = std::fs::read_to_string(&path).map_err(|err| format!("warning: {err}"))?;
        let mut file: TicketFile =
            toml::from_str(&text).map_err(|_| "warning: malformed ticket metadata".to_owned())?;
        let _ = validate_ticket_file(id, &file)?;
        if !file.used {
            return Ok(());
        }
        file.used = false;
        let text = toml::to_string(&file)
            .map_err(|_| "warning: the ticket could not be serialized".to_owned())?;
        self.write_state_file(
            &lease,
            &format!("handoff/{}.toml", id.format()),
            text.as_bytes(),
        )
    }
}

impl DiskCallStore {
    /// Remove the records past their retention, auditing the purge before the first unlink.
    ///
    /// A problem *removing* a record is a warning, never a failure of the call: it is ignored and
    /// leaves the file for a later purge, so one stuck record cannot make every later `put_call`
    /// fail. Only the journal refusing the `purge` event is an error, because the store would
    /// then be writing without an audit trail; nothing is deleted in that case. The caller holds
    /// the write lease and an active journal state scope, so a read-only or broken journal
    /// already refused before any file was touched.
    ///
    /// The event is appended *before* the unlinks. A crash can then leave an event for a file
    /// that is still there (the next purge removes it and audits it again), but never a deleted
    /// record with no event. To keep the count close to the truth, only records that are still
    /// plain, writable files at that moment are counted: one a concurrent writer already removed
    /// (`NotFound`), a non-file, or a read-only file (whose removal fails on Windows) is left
    /// out. A removal that still fails after the event (a sharing violation, a race) leaves the
    /// count as an upper bound in that narrow race only.
    fn purge(&self, journal: &Journal<'_>, expired: &[PathBuf]) -> Result<(), String> {
        #[cfg(any(test, feature = "test-hooks"))]
        {
            let action = self
                .before_purge_append
                .lock()
                .ok()
                .and_then(|mut g| g.take());
            if let Some(action) = action {
                action(self.state_dir());
            }
        }
        let removable: Vec<&PathBuf> = expired
            .iter()
            .filter(|path| {
                std::fs::symlink_metadata(path)
                    .is_ok_and(|meta| meta.file_type().is_file() && !meta.permissions().readonly())
            })
            .collect();
        if removable.is_empty() {
            return Ok(());
        }
        let count = u64::try_from(removable.len())
            .map_err(|_| "warning: too many expired call records".to_owned())?;
        journal
            .append_payload(EventPayload::Purge {
                what: Word::new_static("calls"),
                count: Count(count),
            })
            .map_err(|err| format!("warning: {err}"))?;
        #[cfg(any(test, feature = "test-hooks"))]
        {
            let action = self
                .before_purge_unlink
                .lock()
                .ok()
                .and_then(|mut g| g.take());
            if let Some(action) = action {
                action(self.state_dir());
            }
        }
        for path in removable {
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }
}

fn parse_call_filename(name: &str) -> Option<u64> {
    let bytes = name.as_bytes();
    if bytes.len() <= 7 {
        return None;
    }
    if !bytes[..2].eq_ignore_ascii_case(b"C-")
        || !bytes[bytes.len() - 5..].eq_ignore_ascii_case(b".json")
    {
        return None;
    }
    let digits = &bytes[2..bytes.len() - 5];
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse::<u64>().ok()
}

fn next_handoff_id(state_dir: &Path) -> Option<HandoffId> {
    let dir = state_dir.join("handoff");
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => Some(entries),
        // No folder yet: the first ticket. Any other failure must not reuse id 1.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return None,
    };
    let mut max = 0u32;
    if let Some(entries) = entries {
        for entry in entries {
            let entry = entry.ok()?;
            let Some(name) = entry.file_name().to_str().map(str::to_ascii_uppercase) else {
                continue;
            };
            let stem = name
                .strip_suffix(".ASK.TOML")
                .or_else(|| name.strip_suffix(".TOML"))
                .or_else(|| name.strip_suffix(".TXT"));
            if let Some(id) = stem.and_then(|stem| HandoffId::parse(stem).ok()) {
                max = max.max(id.value());
            }
        }
    }
    max.checked_add(1).and_then(HandoffId::new)
}

fn validate_ticket_file(id: HandoffId, file: &TicketFile) -> Result<StoredTicket, String> {
    if file.ticket_version != 1
        || file.id != id.format()
        || file.pack_seq == 0
        || Template::new(&file.template).is_err()
        || file.context_ids.iter().any(String::is_empty)
    {
        return Err("warning: malformed ticket metadata".to_owned());
    }
    let response_schema = file.response_schema.as_ref().map(|s| s.0.clone());
    let labels =
        parse_labels(&file.labels).ok_or_else(|| "warning: malformed ticket labels".to_owned())?;
    let inputs = file
        .inputs
        .iter()
        .map(|input| {
            if input.id.is_empty() {
                return Err("warning: malformed ticket input".to_owned());
            }
            StoreId::from_root_name(&input.store)
                .map(|store| ItemRef::new(store, input.id.clone()))
                .ok_or_else(|| "warning: malformed ticket input".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(StoredTicket {
        id,
        meta: TicketMeta {
            response_schema,
            pack_seq: file.pack_seq,
            template: file.template.clone(),
            labels,
            context_ids: file.context_ids.clone(),
            inputs,
        },
        used: file.used,
    })
}

fn parse_labels(labels: &[String]) -> Option<LabelSet> {
    if labels.is_empty() {
        return None;
    }
    let ids = labels
        .iter()
        .map(|id| LabelId::parse(id).ok())
        .collect::<Option<Vec<_>>>()?;
    let set = LabelSet::from_ids(ids);
    (!set.contains(&UNLABELLED)).then_some(set)
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CallRecordFile {
    seq: Option<u64>,
    adapter: String,
    endpoint: String,
    model: String,
    template: String,
    purpose: String,
    labels: Vec<String>,
    inputs: Vec<InputFile>,
    policy: String,
    prompt_sha256: String,
    output_sha256: Option<String>,
    system: String,
    prompt: String,
    reply: String,
    tokens_in: u64,
    tokens_out: u64,
    attempts: u64,
    outcome: String,
    keep_days: Option<u32>,
    written_on: Option<String>,
}

impl CallRecordFile {
    fn from_record(seq: u64, record: &CallRecord) -> Self {
        Self {
            seq: Some(seq),
            adapter: record.adapter.clone(),
            endpoint: record.endpoint.clone(),
            model: record.model.clone(),
            template: record.template.clone(),
            purpose: record.purpose.clone(),
            labels: record
                .labels
                .ids()
                .iter()
                .map(LabelId::as_str)
                .map(str::to_owned)
                .collect(),
            inputs: record
                .inputs
                .iter()
                .map(|item| InputFile {
                    store: item.store.as_str().to_owned(),
                    id: item.id.clone(),
                })
                .collect(),
            policy: record.policy.as_str().to_owned(),
            prompt_sha256: record.prompt_sha256.as_str().to_owned(),
            output_sha256: record
                .output_sha256
                .as_ref()
                .map(|sha| sha.as_str().to_owned()),
            system: record.system.clone(),
            prompt: record.prompt.clone(),
            reply: record.reply.clone(),
            tokens_in: record.tokens_in,
            tokens_out: record.tokens_out,
            attempts: record.attempts,
            outcome: record.outcome.clone(),
            keep_days: Some(record.keep_days),
            written_on: Some(record.now.date.to_string()),
        }
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InputFile {
    store: String,
    id: String,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketFile {
    ticket_version: u32,
    id: String,
    pack_seq: u64,
    template: String,
    used: bool,
    labels: Vec<String>,
    context_ids: Vec<String>,
    inputs: Vec<InputFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    response_schema: Option<SchemaToml>,
}

const fn days_from_civil(date: fieldbook_core::CivilDate) -> u64 {
    let y = date.year() as i64 - if date.month() <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = date.month() as i64;
    let d = date.day() as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468).cast_unsigned()
}
