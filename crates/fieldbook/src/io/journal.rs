//! Append-only hash-chained audit journal, file locking, coherent store leases, and crash
//! recovery (`audit-journal`, AD-16, ADR 0004 §12).

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "io::journal is the authorized writer for state/audit/, state/lock, state/store.lock, state/pending.toml and state/generation"
)]

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use fieldbook_core::audit::export::{ExportLine, contiguous_export_coverage};
use fieldbook_core::audit::vocab::{OK_FAILED_OUTCOMES, RESTORE_MODES};
use fieldbook_core::audit::{
    Actor, BackupVerified, Count, DestKind, Event, EventEnvelope, EventPayload, Kind, LabelSet,
    Now, OperationIntent, OperationKey, PendingFile, PendingKey, PendingOperation, PendingWrite,
    RecordRef, RefuseAbout, SemVer, Sha256, StoreId, StoreUid, Verb, Via, Word, WriteSet,
    ZERO_HASH, completed_after_hash, compute_file_hashes, normalize_affected, split_hash_suffix,
    verify_line,
};
use fieldbook_core::backup::{PlannedFile, RestorePlan};
use fieldbook_core::check::{Code, Tree};
use fieldbook_core::egress::{Allowed, Operation, Target, Transfer};

use crate::World;
use crate::io::WorldError;
use crate::io::store_lease::{GenerationStatus, LeaseMode, StoreLease};

/// Default segment rotation threshold (8 MiB).
pub const DEFAULT_SEGMENT_LIMIT: u64 = 8 * 1024 * 1024;

/// Default lock acquisition timeout (3 seconds).
pub const DEFAULT_LOCK_TIMEOUT: Duration = Duration::from_millis(3000);

///Retry interval while waiting for the journal lock (100 ms).
pub const JOURNAL_RETRY_INTERVAL: Duration = Duration::from_millis(100);

/// Retry interval while waiting for the store lock (50 ms).
pub const STORE_RETRY_INTERVAL: Duration = Duration::from_millis(50);

/// Verbs whose writes all land outside the content store (`backup-snapshot`, `audit-export`).
pub const OUTSIDE_STORE_VERBS: &[&str] = &["build", "audit export"];

// Thread-local storage tracking whether the current thread appended an in-store `write.begin`.
//
// Because tests execute concurrently in parallel threads within a single process,
// a thread-local cell provides isolated tracking across verbs without polluting
// `Outcome` struct definitions across the codebase or sharing state between test workers.
std::thread_local! {
    static THREAD_WROTE_STORE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Reset the thread-local `wrote_store` flag for the current thread.
pub fn reset_thread_wrote_store() {
    THREAD_WROTE_STORE.with(|f| f.set(false));
}

/// Return `true` if an in-store `write.begin` was appended on the current thread.
///
/// Because tests execute concurrently in parallel threads within a single process,
/// a thread-local cell provides isolated tracking across verbs without polluting
/// `Outcome` struct definitions across the codebase or sharing state between test workers.
#[must_use]
pub fn thread_wrote_store() -> bool {
    THREAD_WROTE_STORE.with(std::cell::Cell::get)
}

/// Return `true` if an in-store `write.begin` was appended on the current thread.
#[must_use]
pub fn wrote_store() -> bool {
    THREAD_WROTE_STORE.with(std::cell::Cell::get)
}

pub(crate) fn set_thread_wrote_store(val: bool) {
    THREAD_WROTE_STORE.with(|f| f.set(val));
}

/// Errors raised by [`Journal`] operations (mapped to exit code 3 at the CLI boundary).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JournalError {
    /// Another process or transaction holds the journal lock past the retry timeout.
    Busy,
    /// The journal hash chain or tail line is broken and refuses appends.
    BrokenChain(String),
    /// A verb string passed to `Journal::refuse` is not a valid [`Verb`].
    InvalidVerb(String),
    /// The supplied [`StoreLease`] is shared, belongs to foreign roots, or violates lock ordering.
    InvalidLease(String),
    /// The pending write descriptor (`state/pending.toml`) is malformed or mismatches recovery.
    InvalidPending(String),
    /// `settings.toml` could not be parsed or has an invalid `role`.
    Settings(String),
    /// A vocabulary or write-set invariant failed.
    Vocab(String),
    /// A planned file changed on disk after the plan read it; nothing was written.
    Stale(String),
    /// Underlying filesystem I/O failure.
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Error description.
        message: String,
    },
}

impl JournalError {
    /// Construct a [`JournalError::Io`] for `path` and `message`.
    #[must_use]
    pub fn io(path: impl Into<PathBuf>, message: impl Into<String>) -> Self {
        Self::Io {
            path: path.into(),
            message: message.into(),
        }
    }

    /// CLI exit code (`3`) for runtime/I/O/journal errors.
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        3
    }
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => f.write_str("the journal is in use by another fieldbook process"),
            Self::BrokenChain(msg) => write!(f, "broken audit journal chain: {msg}"),
            Self::InvalidVerb(text) => write!(f, "not a verb word: {text}"),
            Self::InvalidLease(msg) => write!(f, "invalid store lease: {msg}"),
            Self::InvalidPending(msg) => write!(f, "pending write error: {msg}"),
            Self::Settings(msg) | Self::Vocab(msg) => f.write_str(msg),
            Self::Stale(path) => write!(
                f,
                "{path} changed while the command was running; nothing was written, run it again"
            ),
            Self::Io { path, message } => write!(f, "{}: {}", path.display(), message),
        }
    }
}

impl std::error::Error for JournalError {}

/// Outcome of [`Journal::recover`].
#[derive(Debug)]
pub enum Recovery {
    /// No pending write existed (or a pre-begin fault with unchanged before-hashes was cleaned up).
    None,
    /// The original `write.begin` is open and live files match before/after hashes; the caller
    /// must finish writing remaining files and call [`Journal::end`].
    Resume {
        /// Retained transaction token for the original `write.begin`.
        audited: Audited,
        /// Original operation intent (preserving allocated IDs and planning date).
        intent: OperationIntent,
    },
    /// All planned files already matched their `after_sha256`; bookkeeping (`write.end`,
    /// `state/generation`, and removal of `state/pending.toml`) has been completed.
    Completed {
        /// Original operation intent.
        intent: OperationIntent,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InProcessLockMode {
    Shared(usize),
    Exclusive,
}

#[derive(Default)]
struct LockRegistry {
    active_files: BTreeMap<PathBuf, InProcessLockMode>,
    thread_journal_locks: Vec<((ThreadId, PathBuf), usize)>,
}

fn lock_registry() -> &'static Mutex<LockRegistry> {
    static REGISTRY: OnceLock<Mutex<LockRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(LockRegistry::default()))
}

type InitPauseHook = Arc<dyn Fn(&Path) + Send + Sync>;

/// Stage within `io::atomic` at which a test hook may inspect or perturb the filesystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtomicStage {
    /// Immediately before `create_dir` creates a missing parent component.
    BeforeMkdir,
    /// Immediately after parent directory validation and before opening the temporary file.
    BeforeTmpOpen,
    /// Immediately after syncing the temporary file and before renaming it into place.
    BeforeRename,
    /// Immediately before unlinking an owned temporary file during error cleanup.
    BeforeCleanup,
    /// Unix only: after the cleanup identity check passed and before the unlink call itself;
    /// models a replacement that lands at the system-call boundary.
    CleanupUnlink,
}

type AtomicStageHook = Arc<dyn Fn(AtomicStage, &Path) + Send + Sync>;

#[derive(Default)]
struct TestHooks {
    init_pause: Option<InitPauseHook>,
    no_state_read_pause: Option<InitPauseHook>,
    write_pause: Vec<(ThreadId, InitPauseHook)>,
    atomic_stage: Vec<(ThreadId, AtomicStageHook)>,
    lock_timeout: Vec<(ThreadId, Duration)>,
    fail_before_begin_append: Vec<ThreadId>,
    fail_after_end_append: Vec<ThreadId>,
    fail_on_backup_end_append: Vec<ThreadId>,
    fail_on_settings_change_append: Vec<ThreadId>,
}

fn set_thread_fault(slot: &mut Vec<ThreadId>, enabled: bool) {
    let tid = std::thread::current().id();
    slot.retain(|&id| id != tid);
    if enabled {
        slot.push(tid);
    }
}

fn take_thread_fault(select: impl FnOnce(&mut TestHooks) -> &mut Vec<ThreadId>) -> bool {
    let tid = std::thread::current().id();
    test_hooks().lock().ok().is_some_and(|mut g| {
        let slot = select(&mut g);
        let before = slot.len();
        slot.retain(|&id| id != tid);
        slot.len() != before
    })
}

fn test_hooks() -> &'static Mutex<TestHooks> {
    static HOOKS: OnceLock<Mutex<TestHooks>> = OnceLock::new();
    HOOKS.get_or_init(|| Mutex::new(TestHooks::default()))
}

/// Set or clear a pause hook called inside `init_state_locks` after creating `state/` and
/// `state/.init` and before creating `state/store.lock` (used by `store_generation` tests).
pub fn set_init_pause_hook(hook: Option<InitPauseHook>) {
    if let Ok(mut guard) = test_hooks().lock() {
        guard.init_pause = hook;
    }
}

/// Set or clear a hook called inside the no-state reader path right after reading the initial
/// snapshot and before confirming `state/` is still absent.
pub fn set_no_state_read_hook(hook: Option<InitPauseHook>) {
    if let Ok(mut guard) = test_hooks().lock() {
        guard.no_state_read_pause = hook;
    }
}

/// Set or clear a pause hook for the current test thread, called inside `io::atomic` right
/// before writing a resolved target (used by `egress_doors` tests).
pub fn set_write_pause_hook(hook: Option<InitPauseHook>) {
    let tid = std::thread::current().id();
    if let Ok(mut guard) = test_hooks().lock() {
        guard.write_pause.retain(|(t, _)| *t != tid);
        if let Some(h) = hook {
            guard.write_pause.push((tid, h));
        }
    }
}

pub(crate) fn run_write_pause_hook(path: &Path) {
    let tid = std::thread::current().id();
    let hook = test_hooks().lock().ok().and_then(|g| {
        g.write_pause
            .iter()
            .find(|(t, _)| *t == tid)
            .map(|(_, h)| Arc::clone(h))
    });
    if let Some(h) = hook {
        h(path);
    }
}

/// Set or clear an atomic-writer stage hook for the current test thread (used by `egress_doors` tests).
pub fn set_atomic_stage_hook(hook: Option<AtomicStageHook>) {
    let tid = std::thread::current().id();
    if let Ok(mut guard) = test_hooks().lock() {
        guard.atomic_stage.retain(|(t, _)| *t != tid);
        if let Some(h) = hook {
            guard.atomic_stage.push((tid, h));
        }
    }
}

pub(crate) fn run_atomic_stage_hook(stage: AtomicStage, path: &Path) {
    let tid = std::thread::current().id();
    let hook = test_hooks().lock().ok().and_then(|g| {
        g.atomic_stage
            .iter()
            .find(|(t, _)| *t == tid)
            .map(|(_, h)| Arc::clone(h))
    });
    if let Some(h) = hook {
        h(stage, path);
    }
}

/// Override the lock acquisition timeout for the current test thread (`None` restores the 3 s default).
pub fn set_lock_timeout_for_test(timeout: Option<Duration>) {
    let tid = std::thread::current().id();
    if let Ok(mut guard) = test_hooks().lock() {
        guard.lock_timeout.retain(|(t, _)| *t != tid);
        if let Some(dur) = timeout {
            guard.lock_timeout.push((tid, dur));
        }
    }
}

/// Arm or disarm a one-shot fault on the current thread right after `state/pending.toml` is written
/// and before `write.begin` is appended (`intent_faults_before_begin_and_after_end_recover`).
pub fn set_fail_before_begin_append(enabled: bool) {
    if let Ok(mut guard) = test_hooks().lock() {
        set_thread_fault(&mut guard.fail_before_begin_append, enabled);
    }
}

/// Arm or disarm a one-shot fault on the current thread right after `write.end` is appended and before
/// `state/generation` and `state/pending.toml` are updated (`intent_faults_before_begin_and_after_end_recover`).
pub fn set_fail_after_end_append(enabled: bool) {
    if let Ok(mut guard) = test_hooks().lock() {
        set_thread_fault(&mut guard.fail_after_end_append, enabled);
    }
}

/// Arm or disarm a one-shot fault on the current thread when appending `backup.end`
/// (`end_append_failure_names_the_removed_snapshots`).
pub fn set_fail_on_backup_end_append(enabled: bool) {
    if let Ok(mut guard) = test_hooks().lock() {
        set_thread_fault(&mut guard.fail_on_backup_end_append, enabled);
    }
}

/// Arm or disarm a one-shot fault on the current thread when appending `settings.change`
/// (`settings_baseline_append_failure_keeps_previous`).
pub fn set_fail_on_settings_change_append(enabled: bool) {
    if let Ok(mut guard) = test_hooks().lock() {
        set_thread_fault(&mut guard.fail_on_settings_change_append, enabled);
    }
}

fn current_lock_timeout() -> Duration {
    let tid = std::thread::current().id();
    test_hooks()
        .lock()
        .ok()
        .and_then(|g| {
            g.lock_timeout
                .iter()
                .find(|(t, _)| *t == tid)
                .map(|(_, d)| *d)
        })
        .unwrap_or(DEFAULT_LOCK_TIMEOUT)
}

/// Normalize a path lexically (resolving `.` and `..` without requiring the path to exist).
#[must_use]
pub fn normalize_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

/// Compare two filesystem paths after lexical normalization.
#[must_use]
pub fn same_path(a: &Path, b: &Path) -> bool {
    normalize_path(a) == normalize_path(b)
}

/// Guard holding a shared or exclusive lock on `state/store.lock`.
#[derive(Debug)]
pub struct StoreLockGuard {
    lock_path: PathBuf,
    file: File,
}

impl Drop for StoreLockGuard {
    fn drop(&mut self) {
        let _ = self.file.unlock();
        if let Ok(mut reg) = lock_registry().lock() {
            match reg.active_files.get_mut(&self.lock_path) {
                Some(InProcessLockMode::Exclusive) => {
                    reg.active_files.remove(&self.lock_path);
                }
                Some(InProcessLockMode::Shared(count)) => {
                    if *count <= 1 {
                        reg.active_files.remove(&self.lock_path);
                    } else {
                        *count -= 1;
                    }
                }
                None => {}
            }
        }
    }
}

/// Guard holding an exclusive lock on `state/lock`.
#[derive(Debug)]
struct JournalLockGuard {
    lock_path: PathBuf,
    state_key: PathBuf,
    thread_id: ThreadId,
    file: File,
}

impl Drop for JournalLockGuard {
    fn drop(&mut self) {
        let _ = self.file.unlock();
        if let Ok(mut reg) = lock_registry().lock() {
            reg.active_files.remove(&self.lock_path);
            let key = (self.thread_id, self.state_key.clone());
            if let Some(pos) = reg.thread_journal_locks.iter().position(|(k, _)| *k == key) {
                if reg.thread_journal_locks[pos].1 <= 1 {
                    reg.thread_journal_locks.swap_remove(pos);
                } else {
                    reg.thread_journal_locks[pos].1 -= 1;
                }
            }
        }
    }
}

fn check_store_precedes_journal(state_dir: &Path) -> Result<(), String> {
    let state_key = normalize_path(state_dir);
    let tid = std::thread::current().id();
    let key = (tid, state_key);
    if let Ok(reg) = lock_registry().lock()
        && reg
            .thread_journal_locks
            .iter()
            .any(|(k, c)| *k == key && *c > 0)
    {
        return Err(
            "lock order violation: cannot acquire store lease while holding journal lease"
                .to_owned(),
        );
    }
    Ok(())
}

/// Private initialization helper that creates a missing state folder and stable
/// `state/lock` and `state/store.lock` files before `store.lock` is acquired.
fn init_state_locks(state_dir: &Path) -> Result<(), WorldError> {
    let audit_dir = state_dir.join("audit");
    let journal_lock = state_dir.join("lock");
    let store_lock = state_dir.join("store.lock");
    let init_marker = state_dir.join(".init");

    if audit_dir.is_dir() && journal_lock.is_file() && store_lock.is_file() && !init_marker.exists()
    {
        return Ok(());
    }

    std::fs::create_dir_all(&audit_dir)
        .map_err(|err| WorldError::new(&audit_dir, err.to_string()))?;

    let _ = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&init_marker);

    OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&journal_lock)
        .map_err(|err| WorldError::new(&journal_lock, err.to_string()))?;

    let pause_hook = test_hooks().lock().ok().and_then(|g| g.init_pause.clone());
    if let Some(hook) = pause_hook {
        hook(state_dir);
    }

    OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&store_lock)
        .map_err(|err| WorldError::new(&store_lock, err.to_string()))?;

    let _ = std::fs::remove_file(&init_marker);
    Ok(())
}

fn acquire_store_lock(state_dir: &Path, exclusive: bool) -> Result<StoreLockGuard, WorldError> {
    check_store_precedes_journal(state_dir).map_err(|msg| WorldError::new(state_dir, msg))?;

    let lock_path = state_dir.join("store.lock");
    let lock_key = normalize_path(&lock_path);
    let timeout = current_lock_timeout();
    let start = Instant::now();

    loop {
        let open_res = if exclusive {
            OpenOptions::new().read(true).write(true).open(&lock_path)
        } else {
            OpenOptions::new().read(true).open(&lock_path)
        };
        let file = open_res.map_err(|err| WorldError::new(&lock_path, err.to_string()))?;

        let mut acquired_in_proc = false;
        if let Ok(mut reg) = lock_registry().lock() {
            match (exclusive, reg.active_files.get_mut(&lock_key)) {
                (true, None) => {
                    reg.active_files
                        .insert(lock_key.clone(), InProcessLockMode::Exclusive);
                    acquired_in_proc = true;
                }
                (false, None) => {
                    reg.active_files
                        .insert(lock_key.clone(), InProcessLockMode::Shared(1));
                    acquired_in_proc = true;
                }
                (false, Some(InProcessLockMode::Shared(n))) => {
                    *n += 1;
                    acquired_in_proc = true;
                }
                _ => {}
            }
        }

        if acquired_in_proc {
            let os_res = if exclusive {
                file.try_lock()
            } else {
                file.try_lock_shared()
            };
            match os_res {
                Ok(()) => {
                    return Ok(StoreLockGuard {
                        lock_path: lock_key,
                        file,
                    });
                }
                Err(_) => {
                    if let Ok(mut reg) = lock_registry().lock() {
                        match reg.active_files.get_mut(&lock_key) {
                            Some(InProcessLockMode::Exclusive) => {
                                reg.active_files.remove(&lock_key);
                            }
                            Some(InProcessLockMode::Shared(n)) => {
                                if *n <= 1 {
                                    reg.active_files.remove(&lock_key);
                                } else {
                                    *n -= 1;
                                }
                            }
                            None => {}
                        }
                    }
                }
            }
        }

        if start.elapsed() >= timeout {
            return Err(WorldError::new(
                &lock_path,
                "the store is in use by another fieldbook process",
            ));
        }
        std::thread::sleep(STORE_RETRY_INTERVAL);
    }
}

fn acquire_journal_lock(state_dir: &Path) -> Result<JournalLockGuard, JournalError> {
    let lock_path = state_dir.join("lock");
    let lock_key = normalize_path(&lock_path);
    let state_key = normalize_path(state_dir);
    let tid = std::thread::current().id();
    let timeout = current_lock_timeout();
    let start = Instant::now();

    loop {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|err| JournalError::io(&lock_path, err.to_string()))?;

        let mut acquired_in_proc = false;
        let tkey = (tid, state_key.clone());
        if let Ok(mut reg) = lock_registry().lock()
            && !reg.active_files.contains_key(&lock_key)
        {
            reg.active_files
                .insert(lock_key.clone(), InProcessLockMode::Exclusive);
            if let Some((_, c)) = reg
                .thread_journal_locks
                .iter_mut()
                .find(|(k, _)| *k == tkey)
            {
                *c += 1;
            } else {
                reg.thread_journal_locks.push((tkey.clone(), 1));
            }
            acquired_in_proc = true;
        }

        if acquired_in_proc {
            match file.try_lock() {
                Ok(()) => {
                    return Ok(JournalLockGuard {
                        lock_path: lock_key,
                        state_key,
                        thread_id: tid,
                        file,
                    });
                }
                Err(_) => {
                    if let Ok(mut reg) = lock_registry().lock() {
                        reg.active_files.remove(&lock_key);
                        if let Some(pos) = reg
                            .thread_journal_locks
                            .iter()
                            .position(|(k, _)| *k == tkey)
                        {
                            if reg.thread_journal_locks[pos].1 <= 1 {
                                reg.thread_journal_locks.swap_remove(pos);
                            } else {
                                reg.thread_journal_locks[pos].1 -= 1;
                            }
                        }
                    }
                }
            }
        }

        if start.elapsed() >= timeout {
            return Err(JournalError::Busy);
        }
        std::thread::sleep(JOURNAL_RETRY_INTERVAL);
    }
}

fn read_generation_status(
    tree_root: &Path,
    state_dir: &Path,
) -> Result<GenerationStatus, WorldError> {
    let pending_path = state_dir.join("pending.toml");
    let gen_path = state_dir.join("generation");

    if pending_path.exists() {
        let raw = std::fs::read_to_string(&pending_path)
            .map_err(|err| WorldError::new(&pending_path, err.to_string()))?;
        let pw = PendingWrite::parse_toml(&raw)
            .map_err(|err| WorldError::new(&pending_path, err.to_string()))?;
        return Ok(GenerationStatus::Pending(pw.source_generation));
    }

    if gen_path.exists() {
        let raw = std::fs::read_to_string(&gen_path)
            .map_err(|err| WorldError::new(&gen_path, err.to_string()))?;
        let sha =
            Sha256::parse(raw.trim()).map_err(|err| WorldError::new(&gen_path, err.to_string()))?;
        return Ok(GenerationStatus::Committed(sha));
    }

    let tree = crate::io::tree::read_tree(tree_root)?;
    Ok(GenerationStatus::Committed(tree.generation_hash()))
}

/// Acquire an exclusive [`StoreLease`] over `state/store.lock` after initializing missing state
/// lock files (`World::write_lease`).
///
/// # Errors
///
/// Returns [`WorldError`] if lock ordering is violated, state lock files cannot be initialized,
/// or the lock cannot be acquired within the timeout.
pub fn acquire_write_lease(tree_root: &Path, state_dir: &Path) -> Result<StoreLease, WorldError> {
    check_store_precedes_journal(state_dir).map_err(|msg| WorldError::new(state_dir, msg))?;
    init_state_locks(state_dir)?;
    let guard = acquire_store_lock(state_dir, true)?;
    let generation = match read_generation_status(tree_root, state_dir) {
        Ok(gen_status) => gen_status,
        Err(_) => {
            let tree = crate::io::tree::read_tree(tree_root)?;
            GenerationStatus::Pending(tree.generation_hash())
        }
    };
    Ok(StoreLease::new(
        tree_root.to_path_buf(),
        state_dir.to_path_buf(),
        LeaseMode::Exclusive,
        generation,
        guard,
    ))
}

/// Acquire a shared [`StoreLease`] over an existing `state/store.lock` without creating state.
///
/// # Errors
///
/// Returns [`WorldError`] if lock ordering is violated, `store.lock` cannot be locked, or
/// the store is in a pending state.
pub fn acquire_read_lease(tree_root: &Path, state_dir: &Path) -> Result<StoreLease, WorldError> {
    check_store_precedes_journal(state_dir).map_err(|msg| WorldError::new(state_dir, msg))?;
    let guard = acquire_store_lock(state_dir, false)?;
    let generation = read_generation_status(tree_root, state_dir)?;
    if generation.is_pending() {
        return Err(WorldError::new(
            state_dir.join("pending.toml"),
            "store has an unfinished pending write that requires recovery",
        ));
    }
    Ok(StoreLease::new(
        tree_root.to_path_buf(),
        state_dir.to_path_buf(),
        LeaseMode::Shared,
        generation,
        guard,
    ))
}

/// Read a coherent [`Tree`] snapshot using a shared [`StoreLease`] or the no-state retry protocol
/// (`World::read_tree`). Never creates a state folder or lock files.
///
/// # Errors
///
/// Returns [`WorldError`] if lock ordering is violated, initialization is incomplete, a pending
/// write requires recovery, or the filesystem cannot be read.
pub fn read_tree_coherent(tree_root: &Path, state_dir: &Path) -> Result<Tree, WorldError> {
    check_store_precedes_journal(state_dir).map_err(|msg| WorldError::new(state_dir, msg))?;

    let timeout = current_lock_timeout();
    let start = Instant::now();
    let init_marker = state_dir.join(".init");
    let store_lock = state_dir.join("store.lock");
    let pending_path = state_dir.join("pending.toml");

    loop {
        if !state_dir.exists() {
            let tree = crate::io::tree::read_tree(tree_root)?;
            let hook = test_hooks()
                .lock()
                .ok()
                .and_then(|g| g.no_state_read_pause.clone());
            if let Some(h) = hook {
                h(state_dir);
            }
            if !state_dir.exists() {
                return Ok(tree);
            }
            if start.elapsed() >= timeout {
                return Err(WorldError::new(
                    state_dir,
                    "concurrent state initialization timed out during read",
                ));
            }
            std::thread::sleep(STORE_RETRY_INTERVAL);
            continue;
        }

        if init_marker.exists() {
            if start.elapsed() >= timeout {
                return Err(WorldError::new(
                    state_dir,
                    "state initialization is incomplete",
                ));
            }
            std::thread::sleep(STORE_RETRY_INTERVAL);
            continue;
        }

        if !store_lock.exists() {
            if pending_path.exists() {
                return Err(WorldError::new(
                    &pending_path,
                    "store has an unfinished pending write that requires recovery",
                ));
            }
            let tree = crate::io::tree::read_tree(tree_root)?;
            if !store_lock.exists() && !init_marker.exists() && !pending_path.exists() {
                return Ok(tree);
            }
            if start.elapsed() >= timeout {
                return Err(WorldError::new(
                    state_dir,
                    "concurrent state lock creation timed out during read",
                ));
            }
            std::thread::sleep(STORE_RETRY_INTERVAL);
            continue;
        }

        let lease = acquire_read_lease(tree_root, state_dir)?;
        return read_locked_snapshot(tree_root, lease.generation_hash(), || {
            crate::io::tree::read_tree(tree_root)
        });
    }
}

fn read_locked_snapshot(
    root: &Path,
    committed: &Sha256,
    mut read_tree: impl FnMut() -> Result<Tree, WorldError>,
) -> Result<Tree, WorldError> {
    let snapshot = read_tree()?;
    // Journal writers share the lock protocol. Hand edits do not, so verify an
    // uncommitted snapshot against a second observation under the same lease.
    if &snapshot.generation_hash() != committed && read_tree()? != snapshot {
        return Err(WorldError::new(
            root,
            "corpus changed while reading a hand-edited generation; retry",
        ));
    }
    Ok(snapshot)
}

/// Read the [`Tree`] under an already-held [`StoreLease`] without reacquiring `store.lock`
/// (`World::read_tree_under`).
///
/// # Errors
///
/// Returns [`WorldError`] if `lease` belongs to foreign roots, or if `lease` is a shared lease
/// and a pending write exists.
pub fn read_tree_under_lease(
    tree_root: &Path,
    state_dir: &Path,
    lease: &StoreLease,
) -> Result<Tree, WorldError> {
    if !lease.matches_roots(tree_root, state_dir) {
        return Err(WorldError::new(
            tree_root,
            "store lease does not match the target Corpus and state roots",
        ));
    }
    let pending_path = state_dir.join("pending.toml");
    if !lease.is_exclusive() && (lease.is_pending() || pending_path.exists()) {
        return Err(WorldError::new(
            &pending_path,
            "pending store generation cannot be read under a shared lease",
        ));
    }
    crate::io::tree::read_tree(tree_root)
}

#[derive(Debug)]
struct ActiveTx {
    _lock: JournalLockGuard,
    has_write_begin: bool,
    state_scope_count: usize,
    recovery: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ApprovedRecovery {
    kind: DestKind,
    policy_hash: String,
    labels: Option<fieldbook_core::audit::LabelSet>,
    transfers: Vec<Transfer>,
}

/// Proof token returned by [`Journal::begin`], [`Journal::begin_export`], [`Journal::begin_backup`],
/// [`Journal::recover`], [`Journal::state_scope`], or [`BackupRecovery::approve`].
///
/// Can only be constructed inside `io::journal`. Dropping an unfinished [`Audited`] token
/// releases its journal lease immediately.
#[derive(Debug)]
pub struct Audited {
    state_only: bool,
    state_dir: PathBuf,
    begin_seq: Option<u64>,
    verb: Option<Verb>,
    labels: Option<fieldbook_core::audit::LabelSet>,
    affected: Vec<RecordRef>,
    export_context: Option<(DestKind, Sha256, Sha256)>,
    active_tx: Arc<Mutex<Option<ActiveTx>>>,
    recovery_approved: Option<Box<ApprovedRecovery>>,
    ended: bool,
}

impl Audited {
    /// Return `true` when this token was produced by [`Journal::state_scope`] (state-only).
    #[must_use]
    pub const fn is_state_only(&self) -> bool {
        self.state_only
    }

    /// Return `true` when this token is the `audit export` transaction, whose files are only ever
    /// created: a name that exists is never replaced (see `atomic::write_outside`).
    #[must_use]
    pub fn creates_only(&self) -> bool {
        self.verb
            .as_ref()
            .is_some_and(|verb| verb.as_str() == "audit export")
    }

    /// Return `true` when this token represents recovery-only authority ([`BackupRecovery`]).
    #[must_use]
    pub const fn is_recovery_only(&self) -> bool {
        self.recovery_approved.is_some()
    }

    /// Check whether `allowed` matches the recovery-approved delivery binding.
    #[must_use]
    pub fn is_approved_recovery(&self, allowed: &Allowed) -> bool {
        let Some(approved) = &self.recovery_approved else {
            return false;
        };
        approved.kind == allowed.kind()
            && approved.policy_hash == allowed.policy_hash()
            && approved.labels.as_ref() == allowed.labels()
            && Some(approved.transfers.as_slice()) == allowed.transfers()
    }

    /// Return the state folder bound to this token.
    #[must_use]
    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// Return the `write.begin` sequence number when this token represents a store write transaction.
    #[must_use]
    pub const fn begin_seq(&self) -> Option<u64> {
        self.begin_seq
    }

    pub(crate) fn has_active_lease(&self) -> bool {
        if self.ended {
            return false;
        }
        self.active_tx
            .lock()
            .ok()
            .and_then(|g| {
                g.as_ref().map(|tx| {
                    if self.is_recovery_only() {
                        tx.recovery
                    } else if self.state_only {
                        tx.state_scope_count > 0
                    } else {
                        tx.has_write_begin
                    }
                })
            })
            .unwrap_or(false)
    }
}

impl Drop for Audited {
    fn drop(&mut self) {
        if self.ended {
            return;
        }
        if let Ok(mut guard) = self.active_tx.lock()
            && let Some(tx) = guard.as_mut()
        {
            if self.is_recovery_only() {
                *guard = None;
                return;
            }
            if self.state_only {
                tx.state_scope_count = tx.state_scope_count.saturating_sub(1);
            } else {
                tx.has_write_begin = false;
            }
            if !tx.has_write_begin && tx.state_scope_count == 0 {
                *guard = None;
            }
        }
    }
}

/// Encoded `backup.begin` event ready to be appended by [`Journal::begin_backup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedBackupBegin {
    /// Sequence number of the prepared event.
    pub seq: u64,
    /// Journal head hash chained from.
    pub head: Sha256,
    /// Segment file name in the audit folder the event will be appended to.
    pub segment: String,
    /// Exact encoded event bytes (including trailing newline).
    pub bytes: Vec<u8>,
    /// The resulting new head hash.
    pub new_head: Sha256,
    pub(crate) labels: LabelSet,
    pub(crate) policy: Sha256,
    pub(crate) snapshot: u32,
    pub(crate) now: Now,
}

/// Information about a `restore.end` event in the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreEndInfo {
    /// Snapshot number.
    pub snapshot: u32,
    /// Restore mode (e.g. "drill").
    pub mode: Word,
    /// Outcome ("ok" or "failed").
    pub outcome: Word,
    /// Optional failing code when outcome is failed.
    pub code: Option<Code>,
    /// Timestamp of the event.
    pub time: Now,
}

/// Everything a restore export is bound to: what is written where.
#[derive(Debug)]
pub struct RestoreExportRequest<'a> {
    /// Identifier number of the snapshot being restored.
    pub snapshot: u32,
    /// Restore mode word (`drill` or `real`).
    pub mode: &'a str,
    /// Provenance label set carried by the snapshot.
    pub labels: &'a LabelSet,
    /// Pure validated restore plan.
    pub plan: &'a RestorePlan,
    /// Planned destination files with their expected hashes and sizes.
    pub files: &'a [PlannedFile],
    /// True when `plan.destination` does not exist yet and must be created.
    pub create_destination: bool,
}

/// Handle to the append-only hash-chained journal under `<state>/audit/`.
///
/// An idle `Journal` holds no file lock; locks are held only during `open`, individual
/// appends, or an active [`Audited`] transaction.
pub struct Journal<'a> {
    world: &'a dyn World,
    state_dir: PathBuf,
    actor: Actor,
    store: StoreId,
    segment_limit: u64,
    active_tx: Arc<Mutex<Option<ActiveTx>>>,
    wrote_store: bool,
    prepared_backup: Mutex<Option<PreparedBackupBegin>>,
}

impl fmt::Debug for Journal<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Journal")
            .field("state_dir", &self.state_dir)
            .field("actor", &self.actor)
            .field("store", &self.store)
            .field("segment_limit", &self.segment_limit)
            .field("wrote_store", &self.wrote_store)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
struct TailState {
    last_seq: u64,
    last_hash: Sha256,
    active_segment: PathBuf,
    active_segment_num: u32,
    active_segment_len: u64,
}

/// Handle to recovery-only mode for an append-refused journal (`backup-snapshot` step 17).
///
/// Keeps the exclusive store lease and journal lock through preparation and delivery.
/// Never appends to the journal, never repairs or initializes a chain.
pub struct BackupRecovery<'a> {
    world: &'a dyn World,
    state_dir: PathBuf,
    active_tx: Arc<Mutex<Option<ActiveTx>>>,
}

impl fmt::Debug for BackupRecovery<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackupRecovery")
            .field("state_dir", &self.state_dir)
            .finish_non_exhaustive()
    }
}

impl<'a> BackupRecovery<'a> {
    /// Return the world instance bound to this recovery handle.
    #[must_use]
    pub fn world(&self) -> &'a dyn World {
        self.world
    }

    /// Return the state directory bound to this recovery handle.
    #[must_use]
    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// Approve an [`Allowed`] token for the final delivery under recovery-only mode.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `allowed` lacks a delivery or is not for destination `backup`.
    pub fn approve(&self, allowed: &Allowed) -> Result<Audited, JournalError> {
        if !allowed.has_delivery() {
            return Err(JournalError::Vocab(
                "BackupRecovery::approve requires a delivery-bound Allowed token".to_owned(),
            ));
        }
        if allowed.kind() != DestKind::Backup {
            return Err(JournalError::Vocab(
                "BackupRecovery::approve requires backup destination".to_owned(),
            ));
        }
        let policy = Sha256::parse(allowed.policy_hash())
            .map_err(|err| JournalError::Vocab(err.to_string()))?;
        let canon_hash_target = allowed
            .transfers()
            .unwrap_or(&[])
            .first()
            .and_then(|t| match &t.target {
                Target::Path(p) => Some(Sha256::digest(p.to_string_lossy().as_bytes())),
                _ => None,
            })
            .unwrap_or_else(|| Sha256::parse(ZERO_HASH).unwrap_or_else(|_| unreachable!()));

        let approved = ApprovedRecovery {
            kind: allowed.kind(),
            policy_hash: allowed.policy_hash().to_owned(),
            labels: allowed.labels().cloned(),
            transfers: allowed
                .transfers()
                .map(<[Transfer]>::to_vec)
                .unwrap_or_default(),
        };

        Ok(Audited {
            state_only: false,
            state_dir: self.state_dir.clone(),
            begin_seq: None,
            verb: None,
            labels: allowed.labels().cloned(),
            affected: Vec::new(),
            export_context: Some((DestKind::Backup, canon_hash_target, policy)),
            active_tx: Arc::clone(&self.active_tx),
            recovery_approved: Some(Box::new(approved)),
            ended: false,
        })
    }
}

impl<'a> Journal<'a> {
    /// Open the audit journal in `state_dir`, recovering any torn tail, appending `journal.open`,
    /// and recording `settings.change` if `settings.toml` changed since the last recorded baseline.
    ///
    /// Releases the initialization lock before returning the idle [`Journal`] handle.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if the journal lock is busy, the existing tail hash is broken,
    /// `settings.toml` is invalid, or an event cannot be written.
    pub fn open(world: &'a dyn World, state_dir: &Path, via: Via) -> Result<Self, JournalError> {
        let tool_version = SemVer::parse(env!("CARGO_PKG_VERSION"))
            .unwrap_or_else(|_| SemVer::parse("0.0.0").unwrap_or_else(|_| unreachable!()));
        Self::open_stamped(world, state_dir, via, tool_version)
    }

    /// Open the journal like [`Journal::open`], recording `tool_version` in the `journal.open`
    /// event instead of the crate version.
    ///
    /// Only tests that rebuild a checked-in journal fixture call this: the fixture pins the
    /// version it was written with, and a release must not change it. The shipped program
    /// always goes through [`Journal::open`], which stamps the real version.
    ///
    /// # Errors
    ///
    /// Same as [`Journal::open`].
    pub fn open_stamped(
        world: &'a dyn World,
        state_dir: &Path,
        via: Via,
        tool_version: SemVer,
    ) -> Result<Self, JournalError> {
        init_state_locks(state_dir).map_err(|err| JournalError::io(err.path(), err.to_string()))?;
        let (role, current_baseline) = crate::io::state::read_role_and_baseline(state_dir)?;
        let actor = Actor::new(world.principal(), role, via);
        let store = StoreId::Corpus;

        let lock = acquire_journal_lock(state_dir)?;
        let mut tail = inspect_and_recover_tail(state_dir, &actor, store, world)?;

        let open_payload = EventPayload::JournalOpen {
            writer: Count::new(0),
            event_schema: Count::new(1),
            tool_version,
            stores: Vec::new(),
        };
        tail = append_event_locked(
            state_dir,
            &tail,
            DEFAULT_SEGMENT_LIMIT,
            world.now(),
            &actor,
            store,
            &open_payload,
        )?;

        let prev_baseline = last_recorded_settings_baseline(state_dir)?;
        if let Some(changed_groups) = current_baseline.diff(prev_baseline.as_ref()) {
            let should_fail = take_thread_fault(|g| &mut g.fail_on_settings_change_append);
            if should_fail {
                return Err(JournalError::io(
                    &tail.active_segment,
                    "injected settings.change append failure",
                ));
            }
            let settings_payload = EventPayload::SettingsChange {
                names: changed_groups,
                baseline: current_baseline,
            };
            let _ = append_event_locked(
                state_dir,
                &tail,
                DEFAULT_SEGMENT_LIMIT,
                world.now(),
                &actor,
                store,
                &settings_payload,
            )?;
        }

        drop(lock);

        let mut journal = Self {
            world,
            state_dir: state_dir.to_path_buf(),
            actor,
            store,
            segment_limit: DEFAULT_SEGMENT_LIMIT,
            active_tx: Arc::new(Mutex::new(None)),
            wrote_store: false,
            prepared_backup: Mutex::new(None),
        };
        crate::policy::observe_on_open(&mut journal)?;
        Ok(journal)
    }

    /// Repair a broken journal chain by moving all existing segments unchanged into
    /// `state/audit/journal.broken-<first_bad_seq>/` and starting a fresh chain with
    /// `journal.open` followed by `journal.recover` (`reason = "broken_chain"`).
    ///
    /// Caller must hold an exclusive [`StoreLease`] covering `state_dir`.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `lease` is not exclusive or does not match roots, if the
    /// journal lock cannot be acquired, or if segment files cannot be moved or written.
    pub fn open_for_repair(
        world: &'a dyn World,
        state_dir: &Path,
        via: Via,
        lease: &StoreLease,
        first_bad_seq: u64,
        last_good_seq: u64,
        last_good_hash: Sha256,
    ) -> Result<PathBuf, JournalError> {
        if !lease.is_exclusive() || !lease.matches_roots(world.tree_root(), state_dir) {
            return Err(JournalError::InvalidLease(
                "open_for_repair requires an exclusive matching StoreLease".to_owned(),
            ));
        }
        init_state_locks(state_dir).map_err(|err| JournalError::io(err.path(), err.to_string()))?;
        let (role, _) = crate::io::state::read_role_and_baseline(state_dir).unwrap_or_else(|_| {
            (
                fieldbook_core::audit::Role::Agent,
                fieldbook_core::audit::SettingsBaseline::absent(),
            )
        });
        let actor = Actor::new(world.principal(), role, via);
        let store = StoreId::Corpus;

        let _lock = acquire_journal_lock(state_dir)?;
        let audit_dir = state_dir.join("audit");
        let broken_dir = audit_dir.join(format!("journal.broken-{first_bad_seq}"));
        if broken_dir.exists() {
            return Err(JournalError::io(
                &broken_dir,
                "repair destination folder already exists",
            ));
        }
        std::fs::create_dir_all(&broken_dir)
            .map_err(|err| JournalError::io(&broken_dir, err.to_string()))?;

        for (_, seg_path) in list_segments(&audit_dir)? {
            if let Some(name) = seg_path.file_name() {
                let dst = broken_dir.join(name);
                std::fs::rename(&seg_path, &dst)
                    .map_err(|err| JournalError::io(&seg_path, err.to_string()))?;
            }
        }

        let first_seg = audit_dir.join("journal.jsonl");
        let zero_hash = Sha256::parse(ZERO_HASH).unwrap_or_else(|_| unreachable!());
        let tail = TailState {
            last_seq: 0,
            last_hash: zero_hash,
            active_segment: first_seg,
            active_segment_num: 1,
            active_segment_len: 0,
        };

        let open_payload = EventPayload::JournalOpen {
            writer: Count::new(0),
            event_schema: Count::new(1),
            tool_version: SemVer::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| SemVer::parse("0.0.0").unwrap_or_else(|_| unreachable!())),
            stores: Vec::new(),
        };
        let tail = append_event_locked(
            state_dir,
            &tail,
            DEFAULT_SEGMENT_LIMIT,
            world.now(),
            &actor,
            store,
            &open_payload,
        )?;

        let recover_payload = EventPayload::JournalRecover {
            reason: Word::new_static("broken_chain"),
            last_seq: Count::new(last_good_seq),
            last_hash: last_good_hash,
        };
        let _ = append_event_locked(
            state_dir,
            &tail,
            DEFAULT_SEGMENT_LIMIT,
            world.now(),
            &actor,
            store,
            &recover_payload,
        )?;

        Ok(broken_dir)
    }

    /// Open the journal in recovery-only mode under `lease` for an append-refused tail (`backup-snapshot` step 17).
    ///
    /// Validates the lease roots, acquires the journal lock after the exclusive store lease,
    /// appends nothing, and never repairs or initializes a chain.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `lease` is not exclusive or mismatches roots, or if
    /// the journal lock cannot be acquired.
    pub fn open_backup_recovery(
        world: &'a dyn World,
        lease: &StoreLease,
    ) -> Result<BackupRecovery<'a>, JournalError> {
        let state_dir = world.state_dir().to_path_buf();
        if !lease.is_exclusive() || !lease.matches_roots(world.tree_root(), &state_dir) {
            return Err(JournalError::InvalidLease(
                "open_backup_recovery requires an exclusive matching StoreLease".to_owned(),
            ));
        }
        init_state_locks(&state_dir)
            .map_err(|err| JournalError::io(err.path(), err.to_string()))?;
        let lock = acquire_journal_lock(&state_dir)?;
        let active_tx = Arc::new(Mutex::new(Some(ActiveTx {
            _lock: lock,
            has_write_begin: false,
            state_scope_count: 0,
            recovery: true,
        })));
        Ok(BackupRecovery {
            world,
            state_dir,
            active_tx,
        })
    }

    /// Override the segment rotation byte limit on this [`Journal`] handle (used in tests).
    pub fn set_segment_limit(&mut self, limit: u64) {
        self.segment_limit = limit;
    }

    /// Return `true` if a `write.begin` for an in-store verb was appended on this handle.
    #[must_use]
    pub const fn wrote_store(&self) -> bool {
        self.wrote_store
    }

    /// Return `true` if an in-store `write.begin` was appended on the current thread.
    #[must_use]
    pub fn thread_wrote_store() -> bool {
        THREAD_WROTE_STORE.with(std::cell::Cell::get)
    }

    /// Reset the thread-local `wrote_store` flag for the current thread.
    pub fn reset_thread_wrote_store() {
        THREAD_WROTE_STORE.with(|f| f.set(false));
    }

    /// Return the event timestamp (`Now`) of the newest event of `kind` across all segments,
    /// or `None` when no event of `kind` has been recorded.
    ///
    /// For [`Kind::AuditExport`], only exports that extend contiguous coverage from sequence 1
    /// advance the returned timestamp.
    #[must_use]
    pub fn last_time_of(&self, kind: Kind) -> Option<Now> {
        if kind == Kind::AuditExport {
            return last_contiguous_export_time(&self.state_dir);
        }
        let audit_dir = self.state_dir.join("audit");
        let segments = list_segments(&audit_dir).ok()?;
        let mut prev_hex = ZERO_HASH.to_owned();
        let mut expected_seq = 1u64;
        let mut newest = None;

        for (_, seg_path) in segments {
            let content = std::fs::read_to_string(&seg_path).ok()?;
            for line in content.lines() {
                if line.is_empty() {
                    continue;
                }
                let Ok(verified) = verify_line(&prev_hex, line) else {
                    break;
                };
                let Ok((event, _)) = Event::parse_line(line) else {
                    break;
                };
                if event.seq != expected_seq {
                    break;
                }
                if event.kind() == kind {
                    newest = Some(event.time);
                }
                prev_hex = verified.hash.as_str().to_owned();
                expected_seq += 1;
            }
        }
        newest
    }

    /// Return every stored journal line in `seq` order across all segments, exactly as written,
    /// including each line feed (`audit-export`).
    ///
    /// # Errors
    ///
    /// Returns [`JournalError::BrokenChain`] when a segment has a malformed line boundary or a
    /// line does not verify, parse, or follow the previous sequence number, or
    /// [`JournalError::Io`] when a segment cannot be read.
    pub fn lines(&self) -> Result<Vec<ExportLine>, JournalError> {
        read_export_lines(&self.state_dir)
    }

    /// Return the `stores` list that this run's `journal.open` event carries, or an empty list.
    #[must_use]
    pub fn stores(&self) -> Vec<StoreUid> {
        let mut stores = Vec::new();
        for event in read_valid_events_prefix(&self.state_dir) {
            if let EventPayload::JournalOpen { stores: opened, .. } = event.payload {
                stores = opened;
            }
        }
        stores
    }

    /// Return the writer index that this run's `journal.open` event carries (`0` when none).
    #[must_use]
    pub fn writer(&self) -> u32 {
        let mut writer = 0u32;
        for event in read_valid_events_prefix(&self.state_dir) {
            if let EventPayload::JournalOpen { writer: count, .. } = event.payload {
                writer = u32::try_from(count.value()).unwrap_or(0);
            }
        }
        writer
    }

    /// Return the highest `to_seq` covered contiguously from sequence 1 by recorded
    /// `audit.export` events, or `None` when no contiguous exported prefix exists.
    #[must_use]
    pub fn last_export_to_seq(&self) -> Option<u64> {
        last_contiguous_export_to_seq(&self.state_dir)
    }

    /// Begin a store write transaction: validate the exclusive [`StoreLease`], persist
    /// `state/pending.toml` with live before-hashes and planned after-hashes, append
    /// `write.begin`, and return an [`Audited`] token retaining the journal lock.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `lease` is not exclusive or mismatches roots, `intent` or
    /// `writes` is invalid, the journal lock is busy, the tail hash is broken, or `pending.toml`
    /// or `write.begin` cannot be written.
    pub fn begin(
        &mut self,
        lease: &StoreLease,
        intent: &OperationIntent,
        writes: &WriteSet,
    ) -> Result<Audited, JournalError> {
        self.begin_expecting(lease, intent, writes, &[])
    }

    /// [`Journal::begin`] for a plan made from a read of the files: each `(path, digest)` in
    /// `expected` is the digest the plan saw (`None` for a file that was absent). If the live
    /// file no longer matches, nothing is recorded or written and the error is
    /// [`JournalError::Stale`], so a save that landed after the plan is never overwritten.
    ///
    /// # Errors
    ///
    /// As [`Journal::begin`], and [`JournalError::Stale`] when a planned file changed.
    pub fn begin_expecting(
        &mut self,
        lease: &StoreLease,
        intent: &OperationIntent,
        writes: &WriteSet,
        expected: &[(&str, Option<Sha256>)],
    ) -> Result<Audited, JournalError> {
        if !lease.is_exclusive() || !lease.matches_roots(self.world.tree_root(), &self.state_dir) {
            return Err(JournalError::InvalidLease(
                "Journal::begin requires an exclusive StoreLease for the same roots".to_owned(),
            ));
        }
        intent
            .validate()
            .map_err(|err| JournalError::Vocab(err.to_string()))?;
        if writes.files.is_empty() {
            return Err(JournalError::Vocab(
                "WriteSet must contain at least one file".to_owned(),
            ));
        }
        let file_hashes = compute_file_hashes(&writes.files)
            .map_err(|err| JournalError::Vocab(err.to_string()))?;
        let affected = normalize_affected(&writes.affected);

        let already_active = self.active_tx.lock().map(|g| g.is_some()).unwrap_or(false);
        if already_active {
            let _ = acquire_journal_lock(&self.state_dir)?;
            return Err(JournalError::Busy);
        }

        let lock = acquire_journal_lock(&self.state_dir)?;
        let tail = inspect_clean_tail(&self.state_dir)?;
        let pending_path = self.state_dir.join("pending.toml");
        if pending_path.exists() {
            return Err(JournalError::InvalidPending(
                "cannot begin a new write while a pending transaction exists; recover it first"
                    .to_owned(),
            ));
        }
        let begin_seq = tail.last_seq + 1;

        let mut pending_files = Vec::with_capacity(writes.files.len());
        for wf in &writes.files {
            let canon_path = fieldbook_core::audit::CorpusPath::parse(&wf.path)
                .map_err(|err| JournalError::Vocab(err.to_string()))?;
            // Ties the retained folder@1 binding to the live store path.
            crate::io::versions::store_folder_v1::check_rel_path(&wf.path).map_err(|refusal| {
                JournalError::Vocab(format!(
                    "store path rule folder@1 refuses `{}`: {}",
                    wf.path,
                    refusal.word()
                ))
            })?;
            let after_sha256 =
                Sha256::parse(&wf.sha256).map_err(|err| JournalError::Vocab(err.to_string()))?;
            let disk_path = self.world.tree_root().join(canon_path.as_str());
            let before_sha256 = if disk_path.is_dir() {
                None
            } else {
                match std::fs::read(&disk_path) {
                    Ok(bytes) => Some(Sha256::digest(&bytes)),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                    Err(err) => return Err(JournalError::io(&disk_path, err.to_string())),
                }
            };
            if let Some((_, seen)) = expected.iter().find(|(p, _)| *p == wf.path)
                && *seen != before_sha256
            {
                return Err(JournalError::Stale(wf.path.clone()));
            }
            pending_files.push(PendingFile {
                path: canon_path,
                before_sha256,
                after_sha256,
            });
        }

        let source_generation = lease.generation_hash().clone();
        let pending_write = PendingWrite {
            schema: 1,
            begin_seq,
            source_generation,
            labels: writes.labels.clone(),
            affected: affected.clone(),
            intent: intent.clone(),
            files: pending_files,
        };
        pending_write
            .validate()
            .map_err(|err| JournalError::InvalidPending(err.to_string()))?;

        write_sync_file(&pending_path, pending_write.to_toml().as_bytes())?;

        let fail_before = take_thread_fault(|g| &mut g.fail_before_begin_append);
        if fail_before {
            return Err(JournalError::io(
                &pending_path,
                "injected fault before write.begin append",
            ));
        }

        let payload = EventPayload::WriteBegin {
            verb: intent.key.verb.clone(),
            labels: writes.labels.clone(),
            files: Count::new(writes.files.len() as u64),
            file_hashes: Some(file_hashes),
            affected: affected.clone(),
            dest: None,
            path_sha256: None,
            policy: None,
        };
        let _ = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;

        if !OUTSIDE_STORE_VERBS.contains(&intent.key.verb.as_str()) {
            self.wrote_store = true;
            set_thread_wrote_store(true);
        }

        if let Ok(mut guard) = self.active_tx.lock() {
            *guard = Some(ActiveTx {
                _lock: lock,
                has_write_begin: true,
                state_scope_count: 0,
                recovery: false,
            });
        }

        Ok(Audited {
            state_only: false,
            state_dir: self.state_dir.clone(),
            begin_seq: Some(begin_seq),
            verb: Some(intent.key.verb.clone()),
            labels: Some(writes.labels.clone()),
            affected,
            export_context: None,
            active_tx: Arc::clone(&self.active_tx),
            recovery_approved: None,
            ended: false,
        })
    }

    /// Begin an outward export/backup write transaction (`core-policy` step 19).
    ///
    /// Requires a delivery-bound [`Allowed`] token, verifies `set.labels` and every file path
    /// and digest in `set.files` against `allowed`'s delivery under the canonical `target_root`,
    /// appends `write.begin` with `dest`, `labels`, `policy`, and `path_sha256` of the canonical
    /// target root (or single-file path), and retains that context in [`Audited`] for [`Journal::end`].
    /// Never creates `state/pending.toml`.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `verb` is invalid, `allowed` has no delivery or mismatches
    /// `set` or `target_root`, the journal lock is busy, or the event cannot be written.
    pub fn begin_export(
        &mut self,
        verb: &str,
        set: &WriteSet,
        allowed: &Allowed,
        target_root: &Path,
    ) -> Result<Audited, JournalError> {
        let parsed_verb =
            Verb::parse(verb).map_err(|_| JournalError::InvalidVerb(verb.to_owned()))?;
        if !allowed.has_delivery() {
            return Err(JournalError::Vocab(
                "begin_export requires a delivery-bound Allowed token".to_owned(),
            ));
        }
        if allowed.labels() != Some(&set.labels) {
            return Err(JournalError::Vocab(
                "WriteSet labels do not match Allowed token labels".to_owned(),
            ));
        }
        if set.files.is_empty() {
            return Err(JournalError::Vocab(
                "WriteSet must contain at least one file".to_owned(),
            ));
        }

        let canon_root = crate::io::root::resolve_outside_path(target_root)
            .map_err(|err| JournalError::Vocab(err.to_string()))?;

        let mut bound_writes: Vec<(PathBuf, String)> = Vec::new();
        for transfer in allowed.transfers().unwrap_or(&[]) {
            if transfer.operation == Operation::Write {
                let Target::Path(bound_path) = &transfer.target else {
                    return Err(JournalError::Vocab(
                        "export delivery write entry must target a path".to_owned(),
                    ));
                };
                let canon_bound = crate::io::root::resolve_outside_path(bound_path)
                    .map_err(|err| JournalError::Vocab(err.to_string()))?;
                if !canon_bound.starts_with(&canon_root) {
                    return Err(JournalError::Vocab(
                        "bound delivery path lies outside target_root".to_owned(),
                    ));
                }
                bound_writes.push((canon_bound, transfer.sha256.clone()));
            }
        }

        if bound_writes.len() != set.files.len() {
            return Err(JournalError::Vocab(
                "WriteSet file count does not match bound delivery writes".to_owned(),
            ));
        }

        let mut set_writes: Vec<(PathBuf, String)> = Vec::with_capacity(set.files.len());
        for wf in &set.files {
            let _ =
                Sha256::parse(&wf.sha256).map_err(|err| JournalError::Vocab(err.to_string()))?;
            let wf_path = Path::new(&wf.path);
            for comp in wf_path.components() {
                if matches!(comp, Component::ParentDir) {
                    return Err(JournalError::Vocab(
                        "export WriteFile path cannot contain `..`".to_owned(),
                    ));
                }
            }
            let resolved_wf = if wf_path.is_absolute() {
                crate::io::root::resolve_outside_path(wf_path)
                    .map_err(|err| JournalError::Vocab(err.to_string()))?
            } else if set.files.len() == 1
                && bound_writes.len() == 1
                && bound_writes[0].0 == canon_root
                && (wf.path.is_empty()
                    || canon_root
                        .file_name()
                        .is_some_and(|n| n == wf_path.as_os_str()))
            {
                canon_root.clone()
            } else {
                crate::io::root::resolve_outside_path(&canon_root.join(wf_path))
                    .map_err(|err| JournalError::Vocab(err.to_string()))?
            };
            if !resolved_wf.starts_with(&canon_root) {
                return Err(JournalError::Vocab(
                    "WriteFile path lies outside target_root".to_owned(),
                ));
            }
            set_writes.push((resolved_wf, wf.sha256.clone()));
        }

        bound_writes.sort();
        set_writes.sort();
        if bound_writes != set_writes {
            return Err(JournalError::Vocab(
                "WriteSet files do not match bound delivery transfers".to_owned(),
            ));
        }

        let canon_hash_target = if set.files.len() == 1 {
            &set_writes[0].0
        } else {
            &canon_root
        };
        let path_sha256 = Sha256::digest(canon_hash_target.to_string_lossy().as_bytes());
        let policy = Sha256::parse(allowed.policy_hash())
            .map_err(|err| JournalError::Vocab(err.to_string()))?;
        let dest = allowed.kind();
        let affected = normalize_affected(&set.affected);

        let already_active = self.active_tx.lock().map(|g| g.is_some()).unwrap_or(false);
        if already_active {
            let _ = acquire_journal_lock(&self.state_dir)?;
            return Err(JournalError::Busy);
        }

        let lock = acquire_journal_lock(&self.state_dir)?;
        let tail = inspect_clean_tail(&self.state_dir)?;
        let begin_seq = tail.last_seq + 1;

        let payload = EventPayload::WriteBegin {
            verb: parsed_verb.clone(),
            labels: set.labels.clone(),
            files: Count::new(set.files.len() as u64),
            file_hashes: None,
            affected: affected.clone(),
            dest: Some(dest),
            path_sha256: Some(path_sha256.clone()),
            policy: Some(policy.clone()),
        };
        let _ = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;

        if !OUTSIDE_STORE_VERBS.contains(&parsed_verb.as_str()) {
            self.wrote_store = true;
            set_thread_wrote_store(true);
        }

        if let Ok(mut guard) = self.active_tx.lock() {
            *guard = Some(ActiveTx {
                _lock: lock,
                has_write_begin: true,
                state_scope_count: 0,
                recovery: false,
            });
        }

        Ok(Audited {
            state_only: false,
            state_dir: self.state_dir.clone(),
            begin_seq: Some(begin_seq),
            verb: Some(parsed_verb),
            labels: Some(set.labels.clone()),
            affected,
            export_context: Some((dest, path_sha256, policy)),
            active_tx: Arc::clone(&self.active_tx),
            recovery_approved: None,
            ended: false,
        })
    }

    /// Finish a store or export write transaction: append `write.end` with the retained `verb`,
    /// `labels`, `affected` references, and optional export context, update `state/generation` and
    /// remove `state/pending.toml` when `outcome == "ok"` for in-store transactions, and release
    /// the journal lock.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `token` is state-only, `outcome` is not `ok` or `failed`,
    /// or the event or generation marker cannot be written.
    pub fn end(&mut self, mut token: Audited, outcome: Word) -> Result<(), JournalError> {
        if token.is_state_only() {
            return Err(JournalError::InvalidLease(
                "state_scope token cannot be passed to Journal::end".to_owned(),
            ));
        }
        if !matches!(outcome.as_str(), "ok" | "failed") {
            return Err(JournalError::Vocab(format!(
                "invalid write.end outcome `{outcome}`"
            )));
        }
        let verb = token.verb.clone().ok_or_else(|| {
            JournalError::InvalidLease("missing verb on Audited token".to_owned())
        })?;
        let labels = token.labels.clone().ok_or_else(|| {
            JournalError::InvalidLease("missing labels on Audited token".to_owned())
        })?;
        let affected = token.affected.clone();
        let (dest, path_sha256, policy) = match &token.export_context {
            Some((d, p, pol)) => (Some(*d), Some(p.clone()), Some(pol.clone())),
            None => (None, None, None),
        };
        let is_export = token.export_context.is_some();

        let tail = inspect_tail_strict(&self.state_dir)?;
        let payload = EventPayload::WriteEnd {
            verb,
            labels,
            affected,
            outcome,
            dest,
            path_sha256,
            policy,
        };
        let _ = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;

        if outcome.as_str() == "ok" && !is_export {
            let fail_after = take_thread_fault(|g| &mut g.fail_after_end_append);
            if fail_after {
                token.ended = true;
                if let Ok(mut guard) = self.active_tx.lock() {
                    *guard = None;
                }
                return Err(JournalError::io(
                    self.state_dir.join("generation"),
                    "injected fault after write.end append",
                ));
            }
            publish_committed_generation(self.world.tree_root(), &self.state_dir)?;
        }

        token.ended = true;
        if let Ok(mut guard) = self.active_tx.lock()
            && let Some(tx) = guard.as_mut()
        {
            tx.has_write_begin = false;
            if tx.state_scope_count == 0 {
                *guard = None;
            }
        }
        Ok(())
    }

    /// Prepare the exact encoded `backup.begin` event bytes, sequence number, and head hash
    /// without appending to the journal.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if the journal tail cannot be inspected.
    pub fn prepare_backup_begin(
        &self,
        labels: &LabelSet,
        policy: &Sha256,
        snapshot: u32,
    ) -> Result<PreparedBackupBegin, JournalError> {
        self.prepare_backup_begin_at(labels, policy, snapshot, self.world.now())
    }

    /// Prepare `backup.begin` with an explicit timestamp.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if the journal tail cannot be inspected.
    pub fn prepare_backup_begin_at(
        &self,
        labels: &LabelSet,
        policy: &Sha256,
        snapshot: u32,
        now: Now,
    ) -> Result<PreparedBackupBegin, JournalError> {
        let tail = inspect_tail_strict(&self.state_dir)?;
        let target_seg_num =
            if tail.active_segment_len > 0 && tail.active_segment_len >= self.segment_limit {
                tail.active_segment_num + 1
            } else {
                tail.active_segment_num
            };
        let segment = segment_filename(target_seg_num);
        let seq = tail.last_seq + 1;
        let env = EventEnvelope {
            actor: self.actor.principal.clone(),
            role: self.actor.role,
            store: self.store,
            via: self.actor.via,
        };
        let payload = EventPayload::BackupBegin {
            labels: labels.clone(),
            dest: DestKind::Backup,
            policy: policy.clone(),
            snapshot: Count::new(u64::from(snapshot)),
        };
        let (mut line, new_hash) = payload.format_line(seq, now, &env, tail.last_hash.as_str());
        line.push('\n');
        let prepared = PreparedBackupBegin {
            seq,
            head: tail.last_hash,
            segment,
            bytes: line.into_bytes(),
            new_head: new_hash,
            labels: labels.clone(),
            policy: policy.clone(),
            snapshot,
            now,
        };
        if let Ok(mut slot) = self.prepared_backup.lock() {
            *slot = Some(prepared.clone());
        }
        Ok(prepared)
    }

    /// Begin a backup transaction: append `backup.begin` exactly matching the prepared event
    /// (re-checking that the journal head is unchanged), and return an [`Audited`] token.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `allowed` lacks a delivery, does not target `backup`,
    /// or mismatches the prepared event, if the journal lock is busy, or if the head hash changed.
    pub fn begin_backup(
        &mut self,
        allowed: &Allowed,
        target: &Path,
        kind: &str,
        snapshot: u32,
    ) -> Result<Audited, JournalError> {
        if !allowed.has_delivery() {
            return Err(JournalError::Vocab(
                "begin_backup requires a delivery-bound Allowed token".to_owned(),
            ));
        }
        if allowed.kind() != DestKind::Backup {
            return Err(JournalError::Vocab(
                "begin_backup requires backup destination".to_owned(),
            ));
        }
        let _target_kind =
            Word::from_closed(kind, fieldbook_core::audit::vocab::BACKUP_TARGET_KINDS)
                .map_err(|_| JournalError::Vocab(format!("invalid target kind: {kind}")))?;

        let allowed_labels = allowed
            .labels()
            .ok_or_else(|| JournalError::Vocab("Allowed token must carry labels".to_owned()))?;
        let policy = Sha256::parse(allowed.policy_hash())
            .map_err(|err| JournalError::Vocab(err.to_string()))?;

        let already_active = self.active_tx.lock().map(|g| g.is_some()).unwrap_or(false);
        if already_active {
            let _ = acquire_journal_lock(&self.state_dir)?;
            return Err(JournalError::Busy);
        }

        let lock = acquire_journal_lock(&self.state_dir)?;
        let tail = inspect_tail_strict(&self.state_dir)?;

        let (target_num, target_path, _base_len) =
            if tail.active_segment_len > 0 && tail.active_segment_len >= self.segment_limit {
                let next_num = tail.active_segment_num + 1;
                let next_path = self
                    .state_dir
                    .join("audit")
                    .join(segment_filename(next_num));
                (next_num, next_path, 0u64)
            } else {
                (
                    tail.active_segment_num,
                    tail.active_segment.clone(),
                    tail.active_segment_len,
                )
            };
        let target_segment_name = segment_filename(target_num);

        let prepared = match self.prepared_backup.lock().ok().and_then(|mut g| g.take()) {
            Some(p) => {
                if p.head != tail.last_hash
                    || p.seq != tail.last_seq + 1
                    || p.segment != target_segment_name
                {
                    return Err(JournalError::InvalidLease(
                        "journal head changed after backup preparation".to_owned(),
                    ));
                }
                if p.snapshot != snapshot || &p.labels != allowed_labels || p.policy != policy {
                    return Err(JournalError::Vocab(
                        "prepared backup parameters do not match begin_backup".to_owned(),
                    ));
                }
                if let Some(transfers) = allowed.transfers() {
                    let mut full_bytes = std::fs::read(&target_path).unwrap_or_default();
                    full_bytes.extend_from_slice(&p.bytes);
                    let expected_sha = fieldbook_core::hash::sha256_hex(&full_bytes);
                    for t in transfers {
                        if let Target::Path(p_target) = &t.target
                            && path_ends_with_audit_segment(p_target, &target_segment_name)
                            && t.sha256 != expected_sha
                        {
                            return Err(JournalError::Vocab(
                                "prepared backup event bytes do not match delivery".to_owned(),
                            ));
                        }
                    }
                }
                p
            }
            None => {
                return Err(JournalError::Vocab(
                    "begin_backup requires a prepared backup begin event".to_owned(),
                ));
            }
        };

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&target_path)
            .map_err(|err| JournalError::io(&target_path, err.to_string()))?;
        file.write_all(&prepared.bytes)
            .map_err(|err| JournalError::io(&target_path, err.to_string()))?;
        file.sync_data()
            .map_err(|err| JournalError::io(&target_path, err.to_string()))?;

        if let Ok(mut guard) = self.active_tx.lock() {
            *guard = Some(ActiveTx {
                _lock: lock,
                has_write_begin: true,
                state_scope_count: 0,
                recovery: false,
            });
        }

        let canon_target =
            crate::io::root::resolve_outside_path(target).unwrap_or_else(|_| target.to_path_buf());
        let path_sha256 = Sha256::digest(canon_target.to_string_lossy().as_bytes());

        Ok(Audited {
            state_only: false,
            state_dir: self.state_dir.clone(),
            begin_seq: Some(prepared.seq),
            verb: Verb::parse("backup").ok(),
            labels: Some(allowed_labels.clone()),
            affected: Vec::new(),
            export_context: Some((DestKind::Backup, path_sha256, policy)),
            active_tx: Arc::clone(&self.active_tx),
            recovery_approved: None,
            ended: false,
        })
    }

    /// Complete a backup transaction: append `backup.end` and release the journal lock.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `token` is invalid or ended, `outcome` is not `ok` or `failed`,
    /// or the event cannot be written.
    #[expect(
        clippy::too_many_arguments,
        reason = "card step 4 and prompt specify 10 arguments for end_backup"
    )]
    pub fn end_backup(
        &mut self,
        mut token: Audited,
        outcome: Word,
        files: u64,
        bytes: u64,
        manifest_sha256: Sha256,
        journal_seq: u64,
        journal_head: Sha256,
        fingerprint: Sha256,
        target_kind: Word,
    ) -> Result<(), JournalError> {
        if token.is_state_only() || token.is_recovery_only() {
            return Err(JournalError::InvalidLease(
                "invalid token passed to end_backup".to_owned(),
            ));
        }
        if !matches!(outcome.as_str(), "ok" | "failed") {
            return Err(JournalError::Vocab(format!(
                "invalid backup.end outcome `{outcome}`"
            )));
        }
        if !fieldbook_core::audit::vocab::BACKUP_TARGET_KINDS.contains(&target_kind.as_str()) {
            return Err(JournalError::Vocab(format!(
                "invalid target kind `{target_kind}`"
            )));
        }

        let tail = inspect_tail_strict(&self.state_dir)?;
        let should_fail = take_thread_fault(|g| &mut g.fail_on_backup_end_append);
        if should_fail {
            return Err(JournalError::io(
                &tail.active_segment,
                "injected backup.end append failure",
            ));
        }
        let payload = EventPayload::BackupEnd {
            outcome,
            files: Count::new(files),
            bytes: Count::new(bytes),
            manifest_sha256,
            journal_seq: Count::new(journal_seq),
            journal_head,
            fingerprint,
            target_kind,
        };
        let _ = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;

        token.ended = true;
        if let Ok(mut guard) = self.active_tx.lock()
            && let Some(tx) = guard.as_mut()
        {
            tx.has_write_begin = false;
            if tx.state_scope_count == 0 {
                *guard = None;
            }
        }
        Ok(())
    }

    /// Append a `refuse` event to the journal, reusing the active transaction lease if one is
    /// held on this [`Journal`] handle or taking a short lock otherwise.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError::InvalidVerb`] (`not a verb word: <text>`) if `verb` is not a valid
    /// [`Verb`], or [`JournalError`] if the lock or append fails.
    pub fn refuse(
        &self,
        verb: Option<&'static str>,
        code: Code,
        reason: Word,
        about: &RefuseAbout,
    ) -> Result<(), JournalError> {
        let parsed_verb = match verb {
            Some(v) => Some(Verb::parse(v).map_err(|_| JournalError::InvalidVerb(v.to_owned()))?),
            None => None,
        };
        if !fieldbook_core::audit::kind::REFUSE_REASONS.contains(&reason.as_str()) {
            return Err(JournalError::Vocab(format!(
                "invalid refuse reason `{reason}`"
            )));
        }

        let has_active = self.active_tx.lock().map(|g| g.is_some()).unwrap_or(false);
        let _short_lock = if has_active {
            None
        } else {
            Some(acquire_journal_lock(&self.state_dir)?)
        };

        let tail = inspect_clean_tail(&self.state_dir)?;
        let payload = EventPayload::Refuse {
            code,
            sha256: about.sha256.clone(),
            name_sha256: about.name_sha256.clone(),
            labels: about.labels.clone(),
            dest: about.dest,
            reason,
            verb: parsed_verb,
            system: about.system.clone(),
            stream: about.stream.clone(),
        };
        let _ = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;
        Ok(())
    }

    /// Append a `refuse` event with `verb = backup` without requiring an unbroken earlier chain,
    /// matching `begin_backup` so a backup refusal after an earlier break is still recorded.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `reason` is invalid or if the lock, tail check, or append fails.
    pub fn refuse_backup(
        &self,
        code: Code,
        reason: Word,
        about: &RefuseAbout,
    ) -> Result<(), JournalError> {
        let parsed_verb = Some(
            Verb::parse("backup").map_err(|_| JournalError::InvalidVerb("backup".to_owned()))?,
        );
        if !fieldbook_core::audit::kind::REFUSE_REASONS.contains(&reason.as_str()) {
            return Err(JournalError::Vocab(format!(
                "invalid refuse reason `{reason}`"
            )));
        }

        let has_active = self.active_tx.lock().map(|g| g.is_some()).unwrap_or(false);
        let _short_lock = if has_active {
            None
        } else {
            Some(acquire_journal_lock(&self.state_dir)?)
        };

        let tail = inspect_tail_strict(&self.state_dir)?;
        let payload = EventPayload::Refuse {
            code,
            sha256: about.sha256.clone(),
            name_sha256: about.name_sha256.clone(),
            labels: about.labels.clone(),
            dest: about.dest,
            reason,
            verb: parsed_verb,
            system: about.system.clone(),
            stream: about.stream.clone(),
        };
        let _ = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;
        Ok(())
    }

    /// Append a `backup.verify` event to the journal.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `outcome` is not `ok` or `failed`, or if the lock or append fails.
    pub fn append_backup_verify(
        &mut self,
        outcome: Word,
        verified: BackupVerified,
    ) -> Result<Now, JournalError> {
        if !matches!(outcome.as_str(), "ok" | "failed") {
            return Err(JournalError::Vocab(format!(
                "invalid backup.verify outcome `{outcome}`"
            )));
        }
        let has_active = self.active_tx.lock().map(|g| g.is_some()).unwrap_or(false);
        let _short_lock = if has_active {
            None
        } else {
            Some(acquire_journal_lock(&self.state_dir)?)
        };
        let tail = inspect_tail_strict(&self.state_dir)?;
        let payload = EventPayload::BackupVerify { outcome, verified };
        let now = self.world.now();
        let _ = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            now,
            &self.actor,
            self.store,
            &payload,
        )?;
        Ok(now)
    }

    /// Append a `backup.prune` event to the journal.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `reason` is invalid, or if the lock or append fails.
    pub fn append_backup_prune(
        &mut self,
        snapshots: &[u32],
        reason: Word,
    ) -> Result<(), JournalError> {
        let count_snaps: Vec<Count> = snapshots
            .iter()
            .map(|&s| Count::new(u64::from(s)))
            .collect();
        let has_active = self.active_tx.lock().map(|g| g.is_some()).unwrap_or(false);
        let _short_lock = if has_active {
            None
        } else {
            Some(acquire_journal_lock(&self.state_dir)?)
        };
        let tail = inspect_tail_strict(&self.state_dir)?;
        let payload = EventPayload::BackupPrune {
            snapshots: count_snaps,
            reason,
        };
        let _ = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;
        Ok(())
    }

    /// Return the timestamp of the newest successful snapshot verify matching
    /// `(target_sha256, snapshot, manifest_sha256)`, or `None` if none matches.
    #[must_use]
    pub fn newest_successful_snapshot_verify(
        &self,
        target_sha256: &Sha256,
        snapshot: u32,
        manifest_sha256: &Sha256,
    ) -> Option<Now> {
        let events = read_valid_events_prefix(&self.state_dir);
        newest_successful_snapshot_verify_events(&events, target_sha256, snapshot, manifest_sha256)
    }

    /// Return the outcome and timestamp of the newest snapshot verify (either "ok" or "failed")
    /// matching `(target_sha256, snapshot, manifest_sha256)`, or `None` if none matches.
    #[must_use]
    pub fn newest_snapshot_verify(
        &self,
        target_sha256: &Sha256,
        snapshot: u32,
        manifest_sha256: &Sha256,
    ) -> Option<(Word, Now)> {
        let events = read_valid_events_prefix(&self.state_dir);
        newest_snapshot_verify_events(&events, target_sha256, snapshot, manifest_sha256)
    }

    /// Return the timestamp of the newest successful snapshot verify across all snapshots,
    /// or `None` if no successful snapshot verification is recorded.
    #[must_use]
    pub fn newest_successful_snapshot_verify_any(&self) -> Option<Now> {
        let events = read_valid_events_prefix(&self.state_dir);
        newest_successful_snapshot_verify_any_events(&events)
    }

    /// Return the newest `restore.end` event information in the journal, or `None` if none recorded.
    #[must_use]
    pub fn newest_restore_end(&self) -> Option<RestoreEndInfo> {
        let events = read_valid_events_prefix(&self.state_dir);
        newest_restore_end_events(&events)
    }

    /// Begin a restore transaction: append `restore.begin` without egress destination or policy,
    /// and return a state-only [`Audited`] token.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError::Vocab`] if `mode` is invalid or `snapshot` is 0,
    /// [`JournalError::Busy`] if a transaction is already active on this handle,
    /// or [`JournalError`] if the journal lock cannot be acquired or the event cannot be appended.
    pub fn begin_restore(
        &mut self,
        snapshot: u32,
        mode: &str,
        labels: &LabelSet,
    ) -> Result<Audited, JournalError> {
        let restore_mode = Word::from_closed(mode, RESTORE_MODES)
            .map_err(|_| JournalError::Vocab(format!("invalid restore mode: {mode}")))?;
        if snapshot == 0 {
            return Err(JournalError::Vocab("snapshot must be >= 1".to_owned()));
        }

        let already_active = self.active_tx.lock().map(|g| g.is_some()).unwrap_or(false);
        if already_active {
            let _ = acquire_journal_lock(&self.state_dir)?;
            return Err(JournalError::Busy);
        }

        let lock = acquire_journal_lock(&self.state_dir)?;
        let tail = inspect_tail_strict(&self.state_dir)?;

        let payload = EventPayload::RestoreBegin {
            snapshot: Count::new(u64::from(snapshot)),
            mode: restore_mode,
            labels: labels.clone(),
            dest: None,
            policy: None,
        };
        let new_tail = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;

        if let Ok(mut guard) = self.active_tx.lock() {
            *guard = Some(ActiveTx {
                _lock: lock,
                has_write_begin: false,
                state_scope_count: 1,
                recovery: false,
            });
        }

        let verb = Verb::parse("restore").map_err(|err| JournalError::Vocab(err.to_string()))?;

        Ok(Audited {
            state_only: true,
            state_dir: self.state_dir.clone(),
            begin_seq: Some(new_tail.last_seq),
            verb: Some(verb),
            labels: Some(labels.clone()),
            affected: Vec::new(),
            export_context: None,
            active_tx: Arc::clone(&self.active_tx),
            recovery_approved: None,
            ended: false,
        })
    }

    /// Begin a restore export transaction: validate the request against the delivery-bound
    /// [`Allowed`] token, append `restore.begin` with export destination and policy hash,
    /// and return an export [`Audited`] token.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError::Vocab`] if `allowed` lacks a delivery binding, targets a non-export
    /// destination, mismatches labels, destinations, hashes, or directory operations, or if
    /// parameters are invalid; returns [`JournalError::Busy`] if a transaction is already active,
    /// or [`JournalError`] if the lock or append fails.
    pub fn begin_restore_export(
        &mut self,
        request: &RestoreExportRequest<'_>,
        allowed: &Allowed,
    ) -> Result<Audited, JournalError> {
        if !allowed.has_delivery() {
            return Err(JournalError::Vocab(
                "begin_restore_export requires a delivery-bound Allowed token".to_owned(),
            ));
        }
        if allowed.kind() != DestKind::Export {
            return Err(JournalError::Vocab(
                "begin_restore_export requires export destination".to_owned(),
            ));
        }
        if allowed.labels() != Some(request.labels) {
            return Err(JournalError::Vocab(
                "RestoreExportRequest labels do not match Allowed token labels".to_owned(),
            ));
        }
        if request.snapshot == 0 {
            return Err(JournalError::Vocab("snapshot must be >= 1".to_owned()));
        }
        let restore_mode = Word::from_closed(request.mode, RESTORE_MODES)
            .map_err(|_| JournalError::Vocab(format!("invalid restore mode: {}", request.mode)))?;
        let policy = Sha256::parse(allowed.policy_hash())
            .map_err(|err| JournalError::Vocab(err.to_string()))?;

        let canon_dest = crate::io::root::resolve_outside_path(&request.plan.destination)
            .map_err(|err| JournalError::Vocab(err.to_string()))?;

        let mut expected_transfers =
            Vec::with_capacity(request.files.len() + usize::from(request.create_destination));
        if request.create_destination {
            let (dir_sha, dir_bytes) = fieldbook_core::egress::hash_tree_manifest(&[]);
            expected_transfers.push(Transfer {
                target: Target::Path(canon_dest.clone()),
                operation: Operation::CreateDir,
                sha256: dir_sha,
                bytes: dir_bytes,
            });
        }
        for file in request.files {
            let _ = Sha256::parse(&file.sha256).map_err(|_| {
                JournalError::Vocab(format!("invalid planned file hash: {}", file.sha256))
            })?;
            let canon_file = crate::io::root::resolve_outside_path(&file.path)
                .map_err(|err| JournalError::Vocab(err.to_string()))?;
            if !canon_file.starts_with(&canon_dest) || canon_file == canon_dest {
                return Err(JournalError::Vocab(format!(
                    "planned file path `{}` lies outside destination `{}`",
                    canon_file.display(),
                    canon_dest.display()
                )));
            }
            expected_transfers.push(Transfer {
                target: Target::Path(canon_file),
                operation: Operation::Write,
                sha256: file.sha256.clone(),
                bytes: file.bytes,
            });
        }
        expected_transfers.sort();
        for w in expected_transfers.windows(2) {
            if w[0] == w[1] {
                return Err(JournalError::Vocab(
                    "planned files contain duplicate entries".to_owned(),
                ));
            }
        }

        let Some(raw_transfers) = allowed.transfers() else {
            return Err(JournalError::Vocab(
                "begin_restore_export requires a delivery-bound Allowed token".to_owned(),
            ));
        };
        let mut actual_transfers = raw_transfers.to_vec();
        actual_transfers.sort();
        for w in actual_transfers.windows(2) {
            if w[0] == w[1] {
                return Err(JournalError::Vocab(
                    "delivery transfers contain duplicates".to_owned(),
                ));
            }
        }

        if actual_transfers.len() > expected_transfers.len() {
            return Err(JournalError::Vocab(
                "delivery transfers contain extra entries".to_owned(),
            ));
        }
        if actual_transfers.len() < expected_transfers.len() {
            return Err(JournalError::Vocab(
                "delivery transfers missing expected entries".to_owned(),
            ));
        }
        for (actual, expected) in actual_transfers.iter().zip(expected_transfers.iter()) {
            if actual != expected {
                if actual.target != expected.target {
                    return Err(JournalError::Vocab(format!(
                        "delivery transfer target mismatch: expected {:?}, got {:?}",
                        expected.target, actual.target
                    )));
                }
                if actual.operation != expected.operation {
                    return Err(JournalError::Vocab(format!(
                        "delivery transfer operation mismatch: expected {:?}, got {:?}",
                        expected.operation, actual.operation
                    )));
                }
                if actual.sha256 != expected.sha256 {
                    return Err(JournalError::Vocab(format!(
                        "delivery transfer hash mismatch: expected {}, got {}",
                        expected.sha256, actual.sha256
                    )));
                }
                if actual.bytes != expected.bytes {
                    return Err(JournalError::Vocab(format!(
                        "delivery transfer byte length mismatch: expected {}, got {}",
                        expected.bytes, actual.bytes
                    )));
                }
                return Err(JournalError::Vocab(
                    "delivery transfers do not match expected restore transfers".to_owned(),
                ));
            }
        }

        let already_active = self.active_tx.lock().map(|g| g.is_some()).unwrap_or(false);
        if already_active {
            let _ = acquire_journal_lock(&self.state_dir)?;
            return Err(JournalError::Busy);
        }

        let lock = acquire_journal_lock(&self.state_dir)?;
        let tail = inspect_tail_strict(&self.state_dir)?;

        let payload = EventPayload::RestoreBegin {
            snapshot: Count::new(u64::from(request.snapshot)),
            mode: restore_mode,
            labels: request.labels.clone(),
            dest: Some(DestKind::Export),
            policy: Some(policy.clone()),
        };
        let new_tail = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;

        if let Ok(mut guard) = self.active_tx.lock() {
            *guard = Some(ActiveTx {
                _lock: lock,
                has_write_begin: true,
                state_scope_count: 0,
                recovery: false,
            });
        }

        let path_sha256 = Sha256::digest(canon_dest.to_string_lossy().as_bytes());
        let verb = Verb::parse("restore").map_err(|err| JournalError::Vocab(err.to_string()))?;

        Ok(Audited {
            state_only: false,
            state_dir: self.state_dir.clone(),
            begin_seq: Some(new_tail.last_seq),
            verb: Some(verb),
            labels: Some(request.labels.clone()),
            affected: Vec::new(),
            export_context: Some((DestKind::Export, path_sha256, policy)),
            active_tx: Arc::clone(&self.active_tx),
            recovery_approved: None,
            ended: false,
        })
    }

    /// Complete a restore transaction: append `restore.end` and release the active transaction lock.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `token` is recovery-only or ended, `mode` is not in
    /// [`RESTORE_MODES`], `outcome` is not `ok` or `failed`, or the event cannot be appended.
    pub fn end_restore(
        &mut self,
        mut token: Audited,
        snapshot: u32,
        mode: &str,
        outcome: &str,
        code: Option<Code>,
    ) -> Result<(), JournalError> {
        if token.is_recovery_only() || token.ended {
            return Err(JournalError::InvalidLease(
                "invalid token passed to end_restore".to_owned(),
            ));
        }
        if snapshot == 0 {
            return Err(JournalError::Vocab("snapshot must be >= 1".to_owned()));
        }
        let restore_mode = Word::from_closed(mode, RESTORE_MODES)
            .map_err(|_| JournalError::Vocab(format!("invalid restore mode: {mode}")))?;
        let restore_outcome = Word::from_closed(outcome, OK_FAILED_OUTCOMES)
            .map_err(|_| JournalError::Vocab(format!("invalid restore outcome: {outcome}")))?;

        let tail = inspect_tail_strict(&self.state_dir)?;
        let payload = EventPayload::RestoreEnd {
            snapshot: Count::new(u64::from(snapshot)),
            mode: restore_mode,
            outcome: restore_outcome,
            code,
        };
        let _ = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;

        token.ended = true;
        if let Ok(mut guard) = self.active_tx.lock()
            && let Some(tx) = guard.as_mut()
        {
            if token.state_only {
                tx.state_scope_count = tx.state_scope_count.saturating_sub(1);
            } else {
                tx.has_write_begin = false;
            }
            if !tx.has_write_begin && tx.state_scope_count == 0 {
                *guard = None;
            }
        }

        Ok(())
    }

    /// Return the `World` bound to this journal handle.
    #[must_use]
    pub fn world(&self) -> &'a dyn World {
        self.world
    }

    /// Return the state directory bound to this journal handle.
    #[must_use]
    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    pub(crate) fn policy_state_scope(&self) -> Result<Audited, JournalError> {
        let mut guard = self
            .active_tx
            .lock()
            .map_err(|_| JournalError::InvalidLease("poisoned transaction mutex".to_owned()))?;
        if let Some(tx) = guard.as_mut() {
            let _ = inspect_tail_strict(&self.state_dir)?;
            tx.state_scope_count += 1;
        } else {
            let lock = acquire_journal_lock(&self.state_dir)?;
            let _ = inspect_tail_strict(&self.state_dir)?;
            *guard = Some(ActiveTx {
                _lock: lock,
                has_write_begin: false,
                state_scope_count: 1,
                recovery: false,
            });
        }
        drop(guard);

        Ok(Audited {
            state_only: true,
            state_dir: self.state_dir.clone(),
            begin_seq: None,
            verb: None,
            labels: None,
            affected: Vec::new(),
            export_context: None,
            active_tx: Arc::clone(&self.active_tx),
            recovery_approved: None,
            ended: false,
        })
    }

    /// Return `true` if the journal hash chain has zero breaks from sequence 1 to head.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        is_journal_chain_clean(&self.state_dir)
    }

    /// Acquire a state-only [`Audited`] token (`Journal::state_scope(&self, lease)`) without
    /// appending any journal event.
    ///
    /// Validates that `lease` is exclusive and belongs to the same roots, acquires (or reuses
    /// an active operation's) journal lock, validates the journal head, and retains the journal
    /// lock until the returned [`Audited`] token is dropped.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `lease` is shared or foreign, the journal lock times out,
    /// or the journal head is broken.
    pub fn state_scope(&self, lease: &StoreLease) -> Result<Audited, JournalError> {
        if !lease.is_exclusive() || !lease.matches_roots(self.world.tree_root(), &self.state_dir) {
            return Err(JournalError::InvalidLease(
                "Journal::state_scope requires an exclusive StoreLease for the same roots"
                    .to_owned(),
            ));
        }

        let mut guard = self
            .active_tx
            .lock()
            .map_err(|_| JournalError::InvalidLease("poisoned transaction mutex".to_owned()))?;

        if let Some(tx) = guard.as_mut() {
            let _ = inspect_tail_strict(&self.state_dir)?;
            tx.state_scope_count += 1;
        } else {
            let lock = acquire_journal_lock(&self.state_dir)?;
            let _ = inspect_tail_strict(&self.state_dir)?;
            *guard = Some(ActiveTx {
                _lock: lock,
                has_write_begin: false,
                state_scope_count: 1,
                recovery: false,
            });
        }
        drop(guard);

        Ok(Audited {
            state_only: true,
            state_dir: self.state_dir.clone(),
            begin_seq: None,
            verb: None,
            labels: None,
            affected: Vec::new(),
            export_context: None,
            active_tx: Arc::clone(&self.active_tx),
            recovery_approved: None,
            ended: false,
        })
    }

    /// Read-only discovery of a pending write's [`PendingKey`] under an exclusive matching
    /// [`StoreLease`].
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `lease` is not exclusive or belongs to foreign roots, or if
    /// `state/pending.toml` is malformed.
    pub fn pending_key(&self, lease: &StoreLease) -> Result<Option<PendingKey>, JournalError> {
        if !lease.is_exclusive() || !lease.matches_roots(self.world.tree_root(), &self.state_dir) {
            return Err(JournalError::InvalidLease(
                "pending_key requires an exclusive matching StoreLease".to_owned(),
            ));
        }
        let pending_path = self.state_dir.join("pending.toml");
        let raw = match std::fs::read_to_string(&pending_path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(JournalError::io(&pending_path, err.to_string())),
        };
        let pw = PendingWrite::parse_toml(&raw)
            .map_err(|err| JournalError::InvalidPending(err.to_string()))?;
        Ok(Some(PendingKey {
            key: pw.intent.key,
            request_sha256: pw.intent.request_sha256,
        }))
    }

    /// Read-only lookup of a pending write's [`PendingOperation`] (intent, allocations, planning
    /// date, and stored [`WriteSet`]) matching `key` and `request_sha256`.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `lease` is not exclusive or belongs to foreign roots, if
    /// `state/pending.toml` is malformed, or if a pending write exists for a different
    /// `OperationKey` or `request_sha256`.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "card signature specifies Sha256 by value"
    )]
    pub fn pending_intent(
        &self,
        lease: &StoreLease,
        key: &OperationKey,
        request_sha256: Sha256,
    ) -> Result<Option<PendingOperation>, JournalError> {
        if !lease.is_exclusive() || !lease.matches_roots(self.world.tree_root(), &self.state_dir) {
            return Err(JournalError::InvalidLease(
                "pending_intent requires an exclusive matching StoreLease".to_owned(),
            ));
        }
        let pending_path = self.state_dir.join("pending.toml");
        let raw = match std::fs::read_to_string(&pending_path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(JournalError::io(&pending_path, err.to_string())),
        };
        let pw = PendingWrite::parse_toml(&raw)
            .map_err(|err| JournalError::InvalidPending(err.to_string()))?;
        if &pw.intent.key != key || pw.intent.request_sha256 != request_sha256 {
            return Err(JournalError::InvalidPending(
                "pending write identity or request_sha256 does not match".to_owned(),
            ));
        }
        Ok(Some(PendingOperation {
            intent: pw.intent.clone(),
            writes: pw.to_write_set(),
        }))
    }

    /// Recover a pending write under an exclusive matching [`StoreLease`].
    ///
    /// Verifies `key`, `request_sha256`, the full path/hash plan in `writes`, and every live file
    /// on disk against the stored `before_sha256` and `after_sha256`.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if `lease` is invalid, `key`/`request_sha256` or `writes`
    /// differs from `pending.toml`, or any live file on disk has a third hash matching neither
    /// `before_sha256` nor `after_sha256`.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "card signature specifies Sha256 by value"
    )]
    pub fn recover(
        &mut self,
        lease: &StoreLease,
        key: &OperationKey,
        request_sha256: Sha256,
        writes: &WriteSet,
    ) -> Result<Recovery, JournalError> {
        if !lease.is_exclusive() || !lease.matches_roots(self.world.tree_root(), &self.state_dir) {
            return Err(JournalError::InvalidLease(
                "recover requires an exclusive matching StoreLease".to_owned(),
            ));
        }
        let pending_path = self.state_dir.join("pending.toml");
        let raw = match std::fs::read_to_string(&pending_path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Recovery::None),
            Err(err) => return Err(JournalError::io(&pending_path, err.to_string())),
        };
        let pw = PendingWrite::parse_toml(&raw)
            .map_err(|err| JournalError::InvalidPending(err.to_string()))?;

        if &pw.intent.key != key || pw.intent.request_sha256 != request_sha256 {
            return Err(JournalError::InvalidPending(
                "recovery key or request_sha256 does not match pending.toml".to_owned(),
            ));
        }

        let expected_ws = pw.to_write_set();
        let norm_supplied_affected = normalize_affected(&writes.affected);
        if writes.labels != expected_ws.labels
            || norm_supplied_affected != expected_ws.affected
            || writes.files != expected_ws.files
        {
            return Err(JournalError::InvalidPending(
                "supplied WriteSet differs from persisted pending.toml plan".to_owned(),
            ));
        }

        let mut all_before = true;
        let mut all_after = true;
        for pf in &pw.files {
            let disk_path = self.world.tree_root().join(pf.path.as_str());
            let live_sha = match std::fs::read(&disk_path) {
                Ok(bytes) => Some(Sha256::digest(&bytes)),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                Err(err) => return Err(JournalError::io(&disk_path, err.to_string())),
            };
            let matches_before = live_sha == pf.before_sha256;
            let matches_after = live_sha.as_ref() == Some(&pf.after_sha256);
            if !matches_before && !matches_after {
                return Err(JournalError::InvalidPending(format!(
                    "live file `{}` matches neither before nor after hash during recovery",
                    pf.path
                )));
            }
            if !matches_before {
                all_before = false;
            }
            if !matches_after {
                all_after = false;
            }
        }

        let lock = acquire_journal_lock(&self.state_dir)?;
        let mut events = Vec::new();
        let tail = inspect_clean_journal(&self.state_dir, |event| events.push(event))?;

        let has_begin = events.iter().any(|e| {
            e.seq == pw.begin_seq
                && matches!(&e.payload, EventPayload::WriteBegin { verb, .. } if verb == &pw.intent.key.verb)
        });
        let has_end = events.iter().any(|e| {
            e.seq > pw.begin_seq
                && matches!(&e.payload, EventPayload::WriteEnd { verb, outcome, .. } if verb == &pw.intent.key.verb && outcome.as_str() == "ok")
        });

        if !has_begin {
            if all_before {
                std::fs::remove_file(&pending_path)
                    .map_err(|err| JournalError::io(&pending_path, err.to_string()))?;
                drop(lock);
                return Ok(Recovery::None);
            }
            return Err(JournalError::InvalidPending(
                "pending.toml has modified files without a recorded write.begin".to_owned(),
            ));
        }

        if all_after {
            if !has_end {
                let end_payload = EventPayload::WriteEnd {
                    verb: pw.intent.key.verb.clone(),
                    labels: pw.labels.clone(),
                    affected: pw.affected.clone(),
                    outcome: Word::new_static("ok"),
                    dest: None,
                    path_sha256: None,
                    policy: None,
                };
                let _ = append_event_locked(
                    &self.state_dir,
                    &tail,
                    self.segment_limit,
                    self.world.now(),
                    &self.actor,
                    self.store,
                    &end_payload,
                )?;
            }
            publish_committed_generation(self.world.tree_root(), &self.state_dir)?;
            drop(lock);
            return Ok(Recovery::Completed { intent: pw.intent });
        }

        if has_end {
            return Err(JournalError::InvalidPending(
                "write.end is recorded in journal but not all files have after_sha256".to_owned(),
            ));
        }

        if let Ok(mut guard) = self.active_tx.lock() {
            *guard = Some(ActiveTx {
                _lock: lock,
                has_write_begin: true,
                state_scope_count: 0,
                recovery: false,
            });
        }

        Ok(Recovery::Resume {
            audited: Audited {
                state_only: false,
                state_dir: self.state_dir.clone(),
                begin_seq: Some(pw.begin_seq),
                verb: Some(pw.intent.key.verb.clone()),
                labels: Some(pw.labels.clone()),
                affected: pw.affected,
                export_context: None,
                active_tx: Arc::clone(&self.active_tx),
                recovery_approved: None,
                ended: false,
            },
            intent: pw.intent,
        })
    }

    /// Return the latest completed after-content hash for `path` in this journal's store from
    /// verified `write.begin` / `write.end (outcome = "ok")` pairs.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if the journal segments cannot be read or verified.
    pub fn completed_after_hash(&self, path: &str) -> Result<Option<Sha256>, JournalError> {
        let events = read_verified_events(&self.state_dir)?;
        Ok(completed_after_hash(&events, self.store, path))
    }

    /// Append an arbitrary [`EventPayload`] under a short journal lock.
    ///
    /// Used by `build_state` in `tests/support/state.rs` and by later verb cards to emit their
    /// own typed event kinds through the real [`Journal`] writer.
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if the lock cannot be acquired, the tail is broken, or the
    /// event cannot be written.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "callers pass owned EventPayload"
    )]
    pub fn append_payload(&self, payload: EventPayload) -> Result<Sha256, JournalError> {
        let has_active = self.active_tx.lock().map(|g| g.is_some()).unwrap_or(false);
        let _short_lock = if has_active {
            None
        } else {
            Some(acquire_journal_lock(&self.state_dir)?)
        };
        let tail = inspect_tail_strict(&self.state_dir)?;
        let next = append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;
        Ok(next.last_hash)
    }

    /// Append one event whose payload is built from the sequence number it is about to get, under
    /// the same journal lock as the append, and return that sequence number (`model-gate`: the
    /// `tx` of an `ai.begin` is the sequence of its own line, so a concurrent writer cannot skew
    /// it).
    ///
    /// # Errors
    ///
    /// Returns [`JournalError`] if the lock, the tail check or the append fails, or `build` fails.
    pub fn append_payload_with_seq<F>(&self, build: F) -> Result<u64, JournalError>
    where
        F: FnOnce(u64) -> Result<EventPayload, JournalError>,
    {
        let has_active = self.active_tx.lock().map(|g| g.is_some()).unwrap_or(false);
        let _short_lock = if has_active {
            None
        } else {
            Some(acquire_journal_lock(&self.state_dir)?)
        };
        let tail = inspect_tail_strict(&self.state_dir)?;
        let seq = tail.last_seq + 1;
        let payload = build(seq)?;
        append_event_locked(
            &self.state_dir,
            &tail,
            self.segment_limit,
            self.world.now(),
            &self.actor,
            self.store,
            &payload,
        )?;
        Ok(seq)
    }
}

/// Remove transient lock files (`state/lock` and `state/store.lock`) after building a static
/// test fixture directory (`build_state`).
///
/// # Errors
///
/// Returns [`JournalError`] if a lock file exists and cannot be removed.
pub fn cleanup_fixture_locks(state_dir: &Path) -> Result<(), JournalError> {
    for name in ["lock", "store.lock", ".init"] {
        let p = state_dir.join(name);
        if p.exists() {
            std::fs::remove_file(&p).map_err(|err| JournalError::io(&p, err.to_string()))?;
        }
    }
    Ok(())
}

/// Write raw bytes to `path` and call `sync_data` (used by `build_state` and `plant` in test support
/// and internal control files so no raw writer exists outside `journal.rs`).
///
/// # Errors
///
/// Returns [`JournalError`] if parent directories or the file cannot be created or written.
pub fn write_sync_file(path: &Path, bytes: &[u8]) -> Result<(), JournalError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| JournalError::io(parent, err.to_string()))?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)
        .map_err(|err| JournalError::io(path, err.to_string()))?;
    file.write_all(bytes)
        .map_err(|err| JournalError::io(path, err.to_string()))?;
    file.sync_data()
        .map_err(|err| JournalError::io(path, err.to_string()))?;
    Ok(())
}

fn publish_committed_generation(tree_root: &Path, state_dir: &Path) -> Result<(), JournalError> {
    let tree = crate::io::tree::read_tree(tree_root)
        .map_err(|err| JournalError::io(err.path(), err.to_string()))?;
    let gen_hash = tree.generation_hash();
    let gen_path = state_dir.join("generation");
    write_sync_file(&gen_path, format!("{gen_hash}\n").as_bytes())?;
    let pending_path = state_dir.join("pending.toml");
    if pending_path.exists() {
        std::fs::remove_file(&pending_path)
            .map_err(|err| JournalError::io(&pending_path, err.to_string()))?;
    }
    Ok(())
}

/// Read raw bytes of a journal segment file (`io::journal` owns segment file I/O).
///
/// # Errors
///
/// Returns [`JournalError::Io`] if `seg_path` cannot be read.
pub fn read_segment_bytes(seg_path: &Path) -> Result<Vec<u8>, JournalError> {
    std::fs::read(seg_path).map_err(|err| JournalError::io(seg_path, err.to_string()))
}

/// List journal segment files (`journal.jsonl`, `journal-0002.jsonl`, ...) in segment-number order.
///
/// # Errors
///
/// Returns [`JournalError`] if `audit_dir` exists and cannot be read.
pub fn list_segments(audit_dir: &Path) -> Result<Vec<(u32, PathBuf)>, JournalError> {
    let iter = match std::fs::read_dir(audit_dir) {
        Ok(iter) => iter,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(JournalError::io(audit_dir, err.to_string())),
    };
    let mut segments = Vec::new();
    for entry in iter {
        let entry = entry.map_err(|err| JournalError::io(audit_dir, err.to_string()))?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(num) = classify_segment_name(name) {
            segments.push((num, path));
        }
    }
    segments.sort_by_key(|(num, _)| *num);
    Ok(segments)
}

fn classify_segment_name(name: &str) -> Option<u32> {
    if name == "journal.jsonl" {
        return Some(1);
    }
    let rest = name.strip_prefix("journal-")?.strip_suffix(".jsonl")?;
    if rest.len() != 4 || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let num: u32 = rest.parse().ok()?;
    if num >= 2 { Some(num) } else { None }
}

fn segment_filename(num: u32) -> String {
    if num <= 1 {
        "journal.jsonl".to_owned()
    } else {
        format!("journal-{num:04}.jsonl")
    }
}

fn path_ends_with_audit_segment(path: &Path, segment_name: &str) -> bool {
    let mut iter = path.components().rev();
    iter.next().map(|c| c.as_os_str()) == Some(std::ffi::OsStr::new(segment_name))
        && iter.next().map(|c| c.as_os_str()) == Some(std::ffi::OsStr::new("audit"))
        && iter.next().map(|c| c.as_os_str()) == Some(std::ffi::OsStr::new("state"))
        && iter.next().map(|c| c.as_os_str()) == Some(std::ffi::OsStr::new("data"))
}

fn inspect_and_recover_tail(
    state_dir: &Path,
    actor: &Actor,
    store: StoreId,
    world: &dyn World,
) -> Result<TailState, JournalError> {
    let audit_dir = state_dir.join("audit");
    let segments = list_segments(&audit_dir)?;
    let zero_hash = Sha256::parse(ZERO_HASH).unwrap_or_else(|_| unreachable!());

    if segments.is_empty() {
        let first_seg = audit_dir.join("journal.jsonl");
        return Ok(TailState {
            last_seq: 0,
            last_hash: zero_hash,
            active_segment: first_seg,
            active_segment_num: 1,
            active_segment_len: 0,
        });
    }

    let mut all_lines: Vec<(u32, PathBuf, String)> = Vec::new();
    let mut last_seg_raw = String::new();
    for (seg_num, seg_path) in &segments {
        let raw = std::fs::read_to_string(seg_path)
            .map_err(|err| JournalError::io(seg_path, err.to_string()))?;
        for line in raw.lines() {
            if !line.is_empty() {
                all_lines.push((*seg_num, seg_path.clone(), line.to_owned()));
            }
        }
        last_seg_raw = raw;
    }

    let &(last_seg_num, ref last_seg_path) = segments.last().unwrap_or_else(|| unreachable!());
    let last_seg_len = std::fs::metadata(last_seg_path)
        .map(|m| m.len())
        .unwrap_or(0);

    if all_lines.is_empty() {
        return Ok(TailState {
            last_seq: 0,
            last_hash: zero_hash,
            active_segment: last_seg_path.clone(),
            active_segment_num: last_seg_num,
            active_segment_len: last_seg_len,
        });
    }

    let last_idx = all_lines.len() - 1;
    let last_line_str = &all_lines[last_idx].2;

    if split_hash_suffix(last_line_str).is_err() {
        let mut prev_hex = ZERO_HASH.to_owned();
        let mut last_valid_seq = 0u64;
        for (_, _, line) in &all_lines[..last_idx] {
            let verified = verify_line(&prev_hex, line)
                .map_err(|err| JournalError::BrokenChain(err.to_string()))?;
            let (event, _) = Event::parse_line(line)
                .map_err(|err| JournalError::BrokenChain(err.to_string()))?;
            if event.seq != last_valid_seq + 1 {
                return Err(JournalError::BrokenChain(format!(
                    "sequence mismatch at line {}",
                    last_valid_seq + 1
                )));
            }
            last_valid_seq = event.seq;
            prev_hex = verified.hash.as_str().to_owned();
        }

        let torn_seq = last_valid_seq + 1;
        let torn_path = audit_dir.join(format!("journal.torn-{torn_seq}"));
        write_sync_file(&torn_path, format!("{last_line_str}\n").as_bytes())?;

        let mut kept = String::new();
        for (seg_n, _, line) in &all_lines[..last_idx] {
            if *seg_n == last_seg_num {
                kept.push_str(line);
                kept.push('\n');
            }
        }
        write_sync_file(last_seg_path, kept.as_bytes())?;

        let last_valid_hash = Sha256::parse(&prev_hex).unwrap_or_else(|_| unreachable!());
        let tail_before_recover = TailState {
            last_seq: last_valid_seq,
            last_hash: last_valid_hash.clone(),
            active_segment: last_seg_path.clone(),
            active_segment_num: last_seg_num,
            active_segment_len: kept.len() as u64,
        };

        let recover_payload = EventPayload::JournalRecover {
            reason: Word::new_static("torn_tail"),
            last_seq: Count::new(last_valid_seq),
            last_hash: last_valid_hash,
        };
        return append_event_locked(
            state_dir,
            &tail_before_recover,
            DEFAULT_SEGMENT_LIMIT,
            world.now(),
            actor,
            store,
            &recover_payload,
        );
    }

    if !last_seg_raw.is_empty() && !last_seg_raw.ends_with('\n') {
        last_seg_raw.push('\n');
        write_sync_file(last_seg_path, last_seg_raw.as_bytes())?;
    }

    inspect_tail_strict(state_dir)
}

fn inspect_clean_tail(state_dir: &Path) -> Result<TailState, JournalError> {
    inspect_clean_journal(state_dir, |_| {})
}

fn inspect_clean_journal(
    state_dir: &Path,
    mut on_event: impl FnMut(Event),
) -> Result<TailState, JournalError> {
    let audit_dir = state_dir.join("audit");
    let segments = list_segments(&audit_dir)?;
    let zero_hash = Sha256::parse(ZERO_HASH).unwrap_or_else(|_| unreachable!());

    if segments.is_empty() {
        let first_seg = audit_dir.join("journal.jsonl");
        return Ok(TailState {
            last_seq: 0,
            last_hash: zero_hash,
            active_segment: first_seg,
            active_segment_num: 1,
            active_segment_len: 0,
        });
    }

    let mut last_seq = 0u64;
    let mut last_hash = zero_hash;
    let mut last_seg_len = 0u64;

    for (_, seg_path) in &segments {
        let raw = std::fs::read_to_string(seg_path)
            .map_err(|err| JournalError::io(seg_path, err.to_string()))?;
        if !raw.is_empty() && !raw.ends_with('\n') {
            return Err(JournalError::BrokenChain(
                "unterminated journal segment line".to_owned(),
            ));
        }
        last_seg_len = raw.len() as u64;
        for line in raw.lines() {
            if line.is_empty() {
                continue;
            }
            let verified = verify_line(last_hash.as_str(), line)
                .map_err(|err| JournalError::BrokenChain(err.to_string()))?;
            let (event, _) = Event::parse_line(line)
                .map_err(|err| JournalError::BrokenChain(err.to_string()))?;
            let expected_seq = last_seq + 1;
            if event.seq != expected_seq {
                return Err(JournalError::BrokenChain(format!(
                    "sequence {} does not match line number {expected_seq}",
                    event.seq
                )));
            }
            last_seq = event.seq;
            last_hash = verified.hash;
            on_event(event);
        }
    }

    let &(last_seg_num, ref last_seg_path) = segments.last().unwrap_or_else(|| unreachable!());
    Ok(TailState {
        last_seq,
        last_hash,
        active_segment: last_seg_path.clone(),
        active_segment_num: last_seg_num,
        active_segment_len: last_seg_len,
    })
}

fn inspect_tail_strict(state_dir: &Path) -> Result<TailState, JournalError> {
    let audit_dir = state_dir.join("audit");
    let segments = list_segments(&audit_dir)?;
    let zero_hash = Sha256::parse(ZERO_HASH).unwrap_or_else(|_| unreachable!());

    if segments.is_empty() {
        let first_seg = audit_dir.join("journal.jsonl");
        return Ok(TailState {
            last_seq: 0,
            last_hash: zero_hash,
            active_segment: first_seg,
            active_segment_num: 1,
            active_segment_len: 0,
        });
    }

    let mut all_lines: Vec<String> = Vec::new();
    let mut last_seg_len = 0u64;
    for (_, seg_path) in &segments {
        let raw = std::fs::read_to_string(seg_path)
            .map_err(|err| JournalError::io(seg_path, err.to_string()))?;
        if !raw.is_empty() && !raw.ends_with('\n') {
            return Err(JournalError::BrokenChain(
                "unterminated journal segment line".to_owned(),
            ));
        }
        last_seg_len = raw.len() as u64;
        for line in raw.lines() {
            if !line.is_empty() {
                all_lines.push(line.to_owned());
            }
        }
    }

    let &(last_seg_num, ref last_seg_path) = segments.last().unwrap_or_else(|| unreachable!());

    if all_lines.is_empty() {
        return Ok(TailState {
            last_seq: 0,
            last_hash: zero_hash,
            active_segment: last_seg_path.clone(),
            active_segment_num: last_seg_num,
            active_segment_len: last_seg_len,
        });
    }

    let mut last_seq = 0u64;
    let mut last_hash = zero_hash;

    for (idx, line) in all_lines.iter().enumerate() {
        let (event, _) =
            Event::parse_line(line).map_err(|err| JournalError::BrokenChain(err.to_string()))?;
        let expected_seq = (idx as u64) + 1;
        if event.seq != expected_seq {
            return Err(JournalError::BrokenChain(format!(
                "sequence {} does not match line number {expected_seq}",
                event.seq
            )));
        }
        let is_last = idx == all_lines.len() - 1;
        match verify_line(last_hash.as_str(), line) {
            Ok(verified) => {
                last_seq = event.seq;
                last_hash = verified.hash;
            }
            Err(err) => {
                if is_last {
                    return Err(JournalError::BrokenChain(err.to_string()));
                }
                let (_, parsed_hash) = split_hash_suffix(line)
                    .map_err(|err| JournalError::BrokenChain(err.to_string()))?;
                last_seq = event.seq;
                last_hash = parsed_hash;
            }
        }
    }

    Ok(TailState {
        last_seq,
        last_hash,
        active_segment: last_seg_path.clone(),
        active_segment_num: last_seg_num,
        active_segment_len: last_seg_len,
    })
}

fn last_recorded_settings_baseline(
    state_dir: &Path,
) -> Result<Option<fieldbook_core::audit::SettingsBaseline>, JournalError> {
    let audit_dir = state_dir.join("audit");
    let segments = list_segments(&audit_dir)?;
    let mut latest = None;
    let mut prev_hex = Some(ZERO_HASH.to_owned());
    let mut expected_seq = 1u64;

    for (_, seg_path) in segments {
        let raw = std::fs::read_to_string(&seg_path)
            .map_err(|err| JournalError::io(&seg_path, err.to_string()))?;
        for line in raw.lines() {
            if line.is_empty() {
                continue;
            }
            let current_pos = expected_seq;
            expected_seq = expected_seq.saturating_add(1);

            let verified_res = prev_hex
                .as_deref()
                .and_then(|prev| verify_line(prev, line).ok());
            match verified_res {
                Some(verified) => {
                    prev_hex = Some(verified.hash.as_str().to_owned());
                    if let Ok((event, _)) = Event::parse_line(line)
                        && event.seq == current_pos
                        && let EventPayload::SettingsChange { baseline, .. } = event.payload
                    {
                        latest = Some(baseline);
                    }
                }
                None => {
                    prev_hex = split_hash_suffix(line)
                        .ok()
                        .map(|(_, parsed_hash)| parsed_hash.as_str().to_owned());
                }
            }
        }
    }
    Ok(latest)
}

/// Returns `true` if the journal hash chain has zero breaks from sequence 1 to head.
#[must_use]
pub fn is_journal_chain_clean(state_dir: &Path) -> bool {
    read_verified_events(state_dir).is_ok()
}

/// Returns `true` when the journal can take one more append under `state_dir`.
///
/// This models what the next append does. Its first step is `init_state_locks`: when the shape
/// it checks is already present it does nothing, and otherwise it creates `state/`, `audit/`,
/// the journal lock and the store lock, any of which can fail. So readiness asks whether that
/// initialization could succeed, then opens the journal lock read and write as the append does,
/// then opens the segment the append would write. When no segment exists the append creates
/// `audit/journal.jsonl`, so the folder that receives it must accept a file. A preview stays
/// free of journal events and lock files either way.
#[must_use]
pub fn journal_can_append(state_dir: &Path) -> bool {
    let audit_dir = state_dir.join("audit");
    let journal_lock = state_dir.join("lock");
    let store_lock = state_dir.join("store.lock");
    let init_marker = state_dir.join(".init");

    // The initialization fast path is exactly this shape; anything else makes it create folders
    // and lock files, and each of those can fail on this state folder.
    let initialized = audit_dir.is_dir()
        && journal_lock.is_file()
        && store_lock.is_file()
        && !init_marker.exists();
    if !initialized && !state_initialization_possible(state_dir) {
        return false;
    }

    // An existing journal lock is opened read and write before any segment is considered.
    if journal_lock.is_file()
        && OpenOptions::new()
            .read(true)
            .write(true)
            .open(&journal_lock)
            .is_err()
    {
        return false;
    }

    let Ok(segments) = list_segments(&audit_dir) else {
        return false;
    };
    if let Some((_, active)) = segments.last() {
        // The append reads every segment to recover and verify the chain, then appends to the
        // active one, so readiness needs both accesses.
        return segments
            .iter()
            .all(|(_, segment)| OpenOptions::new().read(true).open(segment).is_ok())
            && OpenOptions::new().append(true).open(active).is_ok();
    }

    // No segment yet: the append creates `audit/journal.jsonl`. `init_state_locks` creates the
    // audit folder when it is missing, so the file lands in `audit` when that folder exists and
    // in `state_dir` when the folder would be created inside it.
    if audit_dir.is_dir() {
        probe_writable(&audit_dir)
    } else if state_dir.is_dir() {
        probe_writable(state_dir)
    } else {
        // The state folder itself is missing; `state_initialization_possible` already proved its
        // nearest existing ancestor accepts the chain initialization creates.
        true
    }
}

/// Returns `true` when [`init_state_locks`] could do its work under `state_dir`.
///
/// Initialization creates the missing folders and lock files inside the state folder, so a
/// missing `audit`, `lock` or `store.lock` requires the state folder to accept a file, and an
/// existing `lock` or `store.lock` must open the way the writer opens it (read and write): a
/// read-only store lock beside a missing journal lock is exactly the partial state where the
/// writer fails. A missing state folder is initialized under its nearest existing ancestor, so
/// that ancestor must accept the files it will create.
fn state_initialization_possible(state_dir: &Path) -> bool {
    let audit_dir = state_dir.join("audit");

    let state_exists = match std::fs::symlink_metadata(state_dir) {
        Ok(meta) => {
            if !meta.is_dir() {
                return false;
            }
            true
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return false,
    };

    let mut missing = match std::fs::symlink_metadata(&audit_dir) {
        Ok(meta) => {
            if !meta.is_dir() {
                return false;
            }
            false
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => return false,
    };

    // `.init` is advisory: initialization creates and removes it on a best-effort basis, so a
    // marker the process cannot write does not stop the append and is not checked here.
    for name in ["lock", "store.lock"] {
        let path = state_dir.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => {
                if meta.is_dir() || !file_writable(&path) {
                    return false;
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => missing = true,
            Err(_) => return false,
        }
    }

    if !state_exists {
        return nearest_existing_dir(state_dir).is_some_and(|dir| probe_writable(&dir));
    }
    !missing || probe_writable(state_dir)
}

fn nearest_existing_dir(path: &Path) -> Option<PathBuf> {
    let mut ancestor = path.parent();
    while let Some(candidate) = ancestor {
        match std::fs::symlink_metadata(candidate) {
            Ok(meta) if meta.is_dir() => return Some(candidate.to_path_buf()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                ancestor = candidate.parent();
            }
            Ok(_) | Err(_) => return None,
        }
    }
    None
}

fn file_writable(path: &Path) -> bool {
    OpenOptions::new().read(true).write(true).open(path).is_ok()
}

fn probe_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".probe-{}", std::process::id()));
    match OpenOptions::new().create(true).append(true).open(&probe) {
        Ok(file) => {
            drop(file);
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn read_verified_events(state_dir: &Path) -> Result<Vec<Event>, JournalError> {
    let audit_dir = state_dir.join("audit");
    let segments = list_segments(&audit_dir)?;
    let mut events = Vec::new();
    let mut prev_hex = ZERO_HASH.to_owned();
    let mut expected_seq = 1u64;

    for (_, seg_path) in segments {
        let raw = std::fs::read_to_string(&seg_path)
            .map_err(|err| JournalError::io(&seg_path, err.to_string()))?;
        for line in raw.lines() {
            if line.is_empty() {
                continue;
            }
            let verified = verify_line(&prev_hex, line)
                .map_err(|err| JournalError::BrokenChain(err.to_string()))?;
            let (event, _) = Event::parse_line(line)
                .map_err(|err| JournalError::BrokenChain(err.to_string()))?;
            if event.seq != expected_seq {
                return Err(JournalError::BrokenChain(format!(
                    "sequence {} does not match expected {expected_seq}",
                    event.seq
                )));
            }
            prev_hex = verified.hash.as_str().to_owned();
            expected_seq = expected_seq.saturating_add(1);
            events.push(event);
        }
    }
    Ok(events)
}

/// Read every stored journal line in `seq` order across all segments without opening or
/// mutating the journal (`audit-export`).
///
/// Enforces strict UTF-8 and clean `\n`-terminated line boundaries on every segment so no
/// unterminated or blank line can be concatenated across segments into an unverifiable copy.
///
/// # Errors
///
/// Returns [`JournalError::BrokenChain`] when any segment lacks a trailing `\n`, contains a
/// blank line or interior `\r`, or fails chain/sequence verification, or [`JournalError::Io`]
/// when a segment cannot be read.
pub fn read_export_lines(state_dir: &Path) -> Result<Vec<ExportLine>, JournalError> {
    let audit_dir = state_dir.join("audit");
    let segments = list_segments(&audit_dir)?;
    let mut out = Vec::new();
    let mut prev_hex = ZERO_HASH.to_owned();
    let mut expected_seq = 1u64;

    for (_, seg_path) in segments {
        let bytes =
            std::fs::read(&seg_path).map_err(|err| JournalError::io(&seg_path, err.to_string()))?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| JournalError::BrokenChain("journal segment is not UTF-8".to_owned()))?;
        if !text.is_empty() && !text.ends_with('\n') {
            return Err(JournalError::BrokenChain(
                "unterminated journal segment line".to_owned(),
            ));
        }
        for chunk in text.split_inclusive('\n') {
            let Some(raw_line) = chunk.strip_suffix('\n') else {
                return Err(JournalError::BrokenChain(
                    "unterminated journal segment line".to_owned(),
                ));
            };
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            if line.is_empty() || line.contains('\r') {
                return Err(JournalError::BrokenChain(
                    "malformed journal line boundary".to_owned(),
                ));
            }
            let verified = verify_line(&prev_hex, line)
                .map_err(|err| JournalError::BrokenChain(err.to_string()))?;
            let (event, _) = Event::parse_line(line)
                .map_err(|err| JournalError::BrokenChain(err.to_string()))?;
            if event.seq != expected_seq {
                return Err(JournalError::BrokenChain(format!(
                    "sequence {} does not match expected {expected_seq}",
                    event.seq
                )));
            }
            out.push(ExportLine {
                seq: event.seq,
                hash: verified.hash.clone(),
                raw: chunk.to_owned(),
            });
            prev_hex = verified.hash.as_str().to_owned();
            expected_seq = expected_seq.saturating_add(1);
        }
    }

    Ok(out)
}

/// Return the highest sequence number covered contiguously from sequence 1 by recorded
/// `audit.export` events in `state_dir`.
#[must_use]
pub fn last_contiguous_export_to_seq(state_dir: &Path) -> Option<u64> {
    contiguous_export_coverage(&read_valid_events_prefix(state_dir)).map(|cov| cov.covered_to)
}

/// Return the newest timestamp of the receipts forming contiguous `audit.export` coverage
/// from sequence 1 in `state_dir`.
#[must_use]
pub fn last_contiguous_export_time(state_dir: &Path) -> Option<Now> {
    contiguous_export_coverage(&read_valid_events_prefix(state_dir)).map(|cov| cov.newest_time)
}

/// Read all valid events from the journal in segment order, stopping at the first
/// torn, broken, or unverified line.
pub fn read_valid_events_prefix(state_dir: &Path) -> Vec<Event> {
    let audit_dir = state_dir.join("audit");
    let Ok(segments) = list_segments(&audit_dir) else {
        return Vec::new();
    };
    let mut events = Vec::new();
    let mut prev_hex = ZERO_HASH.to_owned();
    let mut expected_seq = 1u64;

    for (_, seg_path) in segments {
        let Ok(raw) = std::fs::read_to_string(&seg_path) else {
            break;
        };
        for line in raw.lines() {
            if line.is_empty() {
                continue;
            }
            let Ok(verified) = verify_line(&prev_hex, line) else {
                return events;
            };
            let Ok((event, _)) = Event::parse_line(line) else {
                return events;
            };
            if event.seq != expected_seq {
                return events;
            }
            prev_hex = verified.hash.as_str().to_owned();
            expected_seq = expected_seq.saturating_add(1);
            events.push(event);
        }
    }
    events
}

/// Return the timestamp of the newest successful snapshot verify matching
/// `(target_sha256, snapshot, manifest_sha256)` within `events`, or `None` if none matches.
#[must_use]
pub fn newest_successful_snapshot_verify_events(
    events: &[Event],
    target_sha256: &Sha256,
    snapshot: u32,
    manifest_sha256: &Sha256,
) -> Option<Now> {
    let count_snap = Count::new(u64::from(snapshot));
    for event in events.iter().rev() {
        if let EventPayload::BackupVerify {
            outcome,
            verified:
                BackupVerified::Snapshot {
                    target_sha256: t,
                    snapshot: s,
                    manifest_sha256: m,
                },
        } = &event.payload
            && outcome.as_str() == "ok"
            && t == target_sha256
            && *s == count_snap
            && m == manifest_sha256
        {
            return Some(event.time);
        }
    }
    None
}

/// Return the outcome and timestamp of the newest snapshot verify (either "ok" or "failed")
/// matching `(target_sha256, snapshot, manifest_sha256)` within `events`, or `None` if none matches.
#[must_use]
pub fn newest_snapshot_verify_events(
    events: &[Event],
    target_sha256: &Sha256,
    snapshot: u32,
    manifest_sha256: &Sha256,
) -> Option<(Word, Now)> {
    let count_snap = Count::new(u64::from(snapshot));
    for event in events.iter().rev() {
        if let EventPayload::BackupVerify {
            outcome,
            verified:
                BackupVerified::Snapshot {
                    target_sha256: t,
                    snapshot: s,
                    manifest_sha256: m,
                },
        } = &event.payload
            && t == target_sha256
            && *s == count_snap
            && m == manifest_sha256
        {
            return Some((*outcome, event.time));
        }
    }
    None
}

/// Return the timestamp of the newest successful snapshot verify across all snapshots in `events`,
/// or `None` if no successful snapshot verification is recorded.
#[must_use]
pub fn newest_successful_snapshot_verify_any_events(events: &[Event]) -> Option<Now> {
    for event in events.iter().rev() {
        if let EventPayload::BackupVerify { outcome, verified } = &event.payload
            && outcome.as_str() == "ok"
            && matches!(verified, BackupVerified::Snapshot { .. })
        {
            return Some(event.time);
        }
    }
    None
}

/// Return the newest `restore.end` event information in `events`, or `None` if none recorded.
#[must_use]
pub fn newest_restore_end_events(events: &[Event]) -> Option<RestoreEndInfo> {
    for event in events.iter().rev() {
        if let EventPayload::RestoreEnd {
            snapshot,
            mode,
            outcome,
            code,
        } = &event.payload
        {
            let snap = u32::try_from(snapshot.0).unwrap_or(0);
            return Some(RestoreEndInfo {
                snapshot: snap,
                mode: *mode,
                outcome: *outcome,
                code: *code,
                time: event.time,
            });
        }
    }
    None
}

fn append_event_locked(
    state_dir: &Path,
    tail: &TailState,
    segment_limit: u64,
    at: Now,
    actor: &Actor,
    store: StoreId,
    payload: &EventPayload,
) -> Result<TailState, JournalError> {
    let seq = tail.last_seq + 1;
    let env = EventEnvelope {
        actor: actor.principal.clone(),
        role: actor.role,
        store,
        via: actor.via,
    };
    let (mut line, new_hash) = payload.format_line(seq, at, &env, tail.last_hash.as_str());
    line.push('\n');

    let (target_num, target_path, base_len) =
        if tail.active_segment_len > 0 && tail.active_segment_len >= segment_limit {
            let next_num = tail.active_segment_num + 1;
            let next_path = state_dir.join("audit").join(segment_filename(next_num));
            (next_num, next_path, 0u64)
        } else {
            (
                tail.active_segment_num,
                tail.active_segment.clone(),
                tail.active_segment_len,
            )
        };

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&target_path)
        .map_err(|err| JournalError::io(&target_path, err.to_string()))?;
    file.write_all(line.as_bytes())
        .map_err(|err| JournalError::io(&target_path, err.to_string()))?;
    file.sync_data()
        .map_err(|err| JournalError::io(&target_path, err.to_string()))?;

    Ok(TailState {
        last_seq: seq,
        last_hash: new_hash,
        active_segment: target_path,
        active_segment_num: target_num,
        active_segment_len: base_len + (line.len() as u64),
    })
}

#[cfg(test)]
mod tests {
    use fieldbook_core::CivilDate;
    use fieldbook_core::audit::{EventPayload, Kind, LabelSet, Now, Via};
    use fieldbook_core::backup::RestorePlan;
    use fieldbook_core::egress::{Decision, Dest, Shipped, check};
    use fieldbook_core::policy::{EffectivePolicy, FloorKind, OwnerSettings, PolicyState};

    use super::*;

    #[test]
    fn a_hand_edited_snapshot_must_be_stable_across_observations() {
        let committed = Tree::new().generation_hash();
        let mut first = Tree::new();
        first.insert_bytes("corpus/note.md", b"first draft");
        let mut second = Tree::new();
        second.insert_bytes("corpus/note.md", b"second draft");
        let mut observations = [first, second].into_iter();
        let snapshot = read_locked_snapshot(Path::new("corpus"), &committed, || {
            Ok(observations.next().expect("at most two tree reads"))
        });
        assert!(
            snapshot.is_err(),
            "a changing hand edit cannot be certified"
        );
    }

    fn test_now() -> Now {
        let d = CivilDate::from_ymd(2026, 3, 1).unwrap();
        Now::new(d, 43_200).unwrap()
    }

    #[test]
    fn begin_restore_then_end_restore_leaves_ordered_events_and_allows_subsequent_begin() {
        let tmp = tempfile::tempdir().unwrap();
        let state_dir = tmp.path().join(".fieldbook");
        let corpus_dir = tmp.path().join("corpus");
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::create_dir_all(&corpus_dir).unwrap();

        let disk = crate::io::Disk::with_state(&corpus_dir, &state_dir);
        let mut journal = Journal::open(&disk, &state_dir, Via::Cli).unwrap();

        let labels = LabelSet::public();
        let token = journal.begin_restore(1, "drill", &labels).unwrap();
        assert!(token.is_state_only());
        assert!(token.has_active_lease());

        journal.end_restore(token, 1, "drill", "ok", None).unwrap();

        let events = read_valid_events_prefix(&state_dir);
        let restore_events: Vec<&Event> = events
            .iter()
            .filter(|e| matches!(e.kind(), Kind::RestoreBegin | Kind::RestoreEnd))
            .collect();
        assert_eq!(restore_events.len(), 2);
        assert_eq!(restore_events[0].kind(), Kind::RestoreBegin);
        assert_eq!(restore_events[1].kind(), Kind::RestoreEnd);

        if let EventPayload::RestoreBegin {
            snapshot,
            mode,
            labels: ev_labels,
            dest,
            policy,
        } = &restore_events[0].payload
        {
            assert_eq!(snapshot.value(), 1);
            assert_eq!(mode.as_str(), "drill");
            assert_eq!(ev_labels, &labels);
            assert!(dest.is_none());
            assert!(policy.is_none());
        } else {
            panic!("expected RestoreBegin payload");
        }

        if let EventPayload::RestoreEnd {
            snapshot,
            mode,
            outcome,
            code,
        } = &restore_events[1].payload
        {
            assert_eq!(snapshot.value(), 1);
            assert_eq!(mode.as_str(), "drill");
            assert_eq!(outcome.as_str(), "ok");
            assert!(code.is_none());
        } else {
            panic!("expected RestoreEnd payload");
        }

        // A second begin_restore after end works.
        let token2 = journal.begin_restore(2, "real", &labels).unwrap();
        assert!(token2.is_state_only());
        journal.end_restore(token2, 2, "real", "ok", None).unwrap();
    }

    #[test]
    fn dropping_unended_begin_restore_releases_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let state_dir = tmp.path().join(".fieldbook");
        let corpus_dir = tmp.path().join("corpus");
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::create_dir_all(&corpus_dir).unwrap();

        let disk = crate::io::Disk::with_state(&corpus_dir, &state_dir);
        let mut journal = Journal::open(&disk, &state_dir, Via::Cli).unwrap();

        let labels = LabelSet::public();
        {
            let token = journal.begin_restore(1, "drill", &labels).unwrap();
            assert!(token.has_active_lease());
        }

        let token2 = journal.begin_restore(1, "drill", &labels).unwrap();
        assert!(token2.has_active_lease());
        journal.end_restore(token2, 1, "drill", "ok", None).unwrap();
    }

    #[test]
    fn begin_restore_export_rejects_token_with_no_delivery() {
        let tmp = tempfile::tempdir().unwrap();
        let state_dir = tmp.path().join(".fieldbook");
        let corpus_dir = tmp.path().join("corpus");
        let export_dest = tmp.path().join("restored");
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::create_dir_all(&corpus_dir).unwrap();

        let disk = crate::io::Disk::with_state(&corpus_dir, &state_dir);
        let mut journal = Journal::open(&disk, &state_dir, Via::Cli).unwrap();

        let eff = EffectivePolicy::new(&PolicyState::Floor(FloorKind::A), &OwnerSettings::unset());
        let Decision::Allowed(selection_token) = check(
            &eff,
            &Dest::Export {
                path: export_dest.to_string_lossy().into_owned(),
            },
            Some(&LabelSet::public()),
            None,
            test_now(),
            Shipped::Never,
        ) else {
            panic!("expected selection Allowed token");
        };

        let plan = RestorePlan {
            destination: export_dest.clone(),
            roots: Vec::new(),
        };
        let request = RestoreExportRequest {
            snapshot: 1,
            mode: "drill",
            labels: &LabelSet::public(),
            plan: &plan,
            files: &[],
            create_destination: false,
        };

        let res = journal.begin_restore_export(&request, &selection_token);
        assert!(
            matches!(res, Err(JournalError::Vocab(_))),
            "expected Vocab error for token with no delivery, got {res:?}"
        );

        let events = read_valid_events_prefix(&state_dir);
        assert!(
            !events
                .iter()
                .any(|e| matches!(e.kind(), Kind::RestoreBegin | Kind::RestoreEnd)),
            "no restore events should have been appended"
        );
    }

    #[test]
    fn fail_after_end_append_isolates_concurrent_threads() {
        use std::sync::Barrier;

        use fieldbook_core::audit::{
            Id, OperationIntent, OperationKey, RecordRef, StoreId, Verb, WriteFile, WriteSet,
            request_sha256,
        };

        let run_end = |label: &str| -> Result<(), JournalError> {
            let tmp = tempfile::tempdir().expect("tempdir");
            let state_dir = tmp.path().join(".fieldbook");
            let corpus_dir = tmp.path().join("corpus");
            std::fs::create_dir_all(&state_dir).expect("create state");
            std::fs::create_dir_all(&corpus_dir).expect("create corpus");

            let disk = crate::io::Disk::with_state(tmp.path(), &state_dir);
            let mut journal = Journal::open(&disk, &state_dir, Via::Cli).expect("open journal");
            let lease = disk.write_lease().expect("write lease");

            let rel = "corpus/note.md";
            let payload = format!("payload-{label}");
            let verb = Verb::parse("verify").expect("verb");
            let req = request_sha256(&[("label", label.as_bytes())]).expect("req hash");
            let key = OperationKey::new(verb, req.clone());
            let intent = OperationIntent {
                schema: 1,
                key,
                request_sha256: req,
                allocated: Vec::new(),
                allocated_store_uid: None,
                planned_on: CivilDate::from_ymd(2026, 3, 1).expect("date"),
            };
            let writes = WriteSet {
                labels: LabelSet::public(),
                files: vec![WriteFile::new(
                    rel.to_owned(),
                    Sha256::digest(payload.as_bytes()).as_str(),
                )],
                affected: vec![RecordRef::new(
                    StoreId::Corpus,
                    Id::parse("CL-CMP-0001").expect("id"),
                )],
            };
            let audited = journal
                .begin_expecting(&lease, &intent, &writes, &[(rel, None)])
                .expect("begin_expecting");
            disk.write_file(&audited, &tmp.path().join(rel), payload.as_bytes())
                .expect("write file");
            journal.end(audited, Word::new_static("ok"))
        };

        let barrier_armed = Barrier::new(2);
        let barrier_disarmed = Barrier::new(2);
        let barrier_rearmed = Barrier::new(2);

        let (t1_results, t2_results) = std::thread::scope(|s| {
            let t1 = s.spawn(|| {
                // Phase 1: both threads arm simultaneously; neither may clobber the other.
                set_fail_after_end_append(true);
                barrier_armed.wait();
                let res1 = run_end("t1-phase1");
                let res_oneshot = run_end("t1-oneshot");

                // Phase 2: thread 2 disarming must not disarm thread 1.
                set_fail_after_end_append(true);
                barrier_rearmed.wait();
                barrier_disarmed.wait();
                let res2 = run_end("t1-phase2");
                set_fail_after_end_append(false);
                (res1, res_oneshot, res2)
            });

            let t2 = s.spawn(|| {
                // Phase 1: both threads arm simultaneously; neither may clobber the other.
                set_fail_after_end_append(true);
                barrier_armed.wait();
                let res1 = run_end("t2-phase1");

                // Phase 2: arm then disarm thread 2 while thread 1 remains armed.
                set_fail_after_end_append(true);
                barrier_rearmed.wait();
                set_fail_after_end_append(false);
                barrier_disarmed.wait();
                let res2 = run_end("t2-phase2");
                (res1, res2)
            });

            (t1.join().expect("join t1"), t2.join().expect("join t2"))
        });

        let (t1_p1, t1_oneshot, t1_p2) = t1_results;
        let (t2_p1, t2_p2) = t2_results;
        assert!(
            t1_p1.is_err(),
            "thread 1 must observe its own armed fail_after_end_append fault"
        );
        assert!(
            t2_p1.is_err(),
            "thread 2 must observe its own armed fail_after_end_append fault"
        );
        assert!(t1_oneshot.is_ok(), "fault must be one-shot on thread 1");
        assert!(
            t1_p2.is_err(),
            "disarming thread 2 must not clear thread 1's armed fault"
        );
        assert!(t2_p2.is_ok(), "disarmed thread 2 must succeed");
    }
}
