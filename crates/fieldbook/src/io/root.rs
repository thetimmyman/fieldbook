//! Canonical input-path hashing (`input_path_sha256`), Git work-tree / ignored Home State
//! context resolution (`git_context`), and bounded store roots (`RootPath`, `Roots`)
//! (`add-new-and-edition`, `core-policy`).

#![expect(
    clippy::disallowed_methods,
    reason = "io::root canonicalizes paths and inspects .git and .gitignore on disk"
)]

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

use fieldbook_core::audit::Sha256;
use fieldbook_core::hash::Sha256Stream;
use fieldbook_core::labels::{GitContext, StoreId, fieldbook_is_ignored};

use crate::World;
use crate::io::Error;

const INPUT_PATH_DOMAIN: &[u8] = b"input-path 1\n";

/// A bounded root folder paired with the [`StoreId`] it holds (`core-policy` step 11).
///
/// Has private fields and a private constructor (`RootPath::new`); only [`Roots`] in this
/// module constructs [`RootPath`] values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootPath {
    path: PathBuf,
    store: StoreId,
}

impl RootPath {
    fn new(path: PathBuf, store: StoreId) -> Self {
        Self { path, store }
    }

    /// Returns the filesystem path of this root folder.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the [`StoreId`] held by this root folder.
    #[must_use]
    pub const fn store(&self) -> StoreId {
        self.store
    }
}

/// The bounded root folders held by [`crate::io::Disk`] (`core-policy` step 11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roots {
    /// The Corpus root (`StoreId::Corpus`).
    pub corpus: RootPath,
    /// The State root (`StoreId::State`).
    pub state: RootPath,
    /// Default Home `.fieldbook` state folder (`StoreId::State`).
    pub(crate) home_state: RootPath,
}

impl Roots {
    /// Constructs [`Roots`] for the Home layout from `corpus` and `state`.
    #[must_use]
    pub fn at_home(corpus: &Path, state: &Path) -> Self {
        Self {
            corpus: RootPath::new(corpus.to_path_buf(), StoreId::Corpus),
            state: RootPath::new(state.to_path_buf(), StoreId::State),
            home_state: RootPath::new(corpus.join(".fieldbook"), StoreId::State),
        }
    }
}

/// Resolves `rel` inside `root` by canonicalizing existing ancestors and checking that the
/// resolved target remains strictly inside the canonical `root` on whole components.
///
/// Any `..` escape, symlink-parent escape, or Windows junction-parent escape returns
/// [`Error::OutOfScope`].
pub(crate) fn resolve_in_root(root: &RootPath, rel: &Path) -> Result<PathBuf, Error> {
    let raw_target = if rel.is_absolute() {
        rel.to_path_buf()
    } else {
        root.path().join(rel)
    };

    if rel.as_os_str().is_empty() {
        return Err(Error::OutOfScope(raw_target));
    }

    let rel_tail = if rel.is_absolute() {
        let Ok(stripped) = rel.strip_prefix(root.path()) else {
            return Err(Error::OutOfScope(raw_target));
        };
        if stripped.as_os_str().is_empty() {
            return Err(Error::OutOfScope(raw_target));
        }
        stripped.to_path_buf()
    } else {
        rel.to_path_buf()
    };

    let canon_root = resolve_canonical_with_tail(Path::new("."), root.path())
        .map_err(|_| Error::OutOfScope(raw_target.clone()))?;

    let mut cur_canon = canon_root.clone();
    for comp in rel_tail.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if cur_canon == canon_root
                    || !cur_canon.pop()
                    || !cur_canon.starts_with(&canon_root)
                {
                    return Err(Error::OutOfScope(raw_target));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(Error::OutOfScope(raw_target));
            }
            Component::Normal(part) => {
                let candidate = cur_canon.join(part);
                match std::fs::symlink_metadata(&candidate) {
                    Ok(_) => {
                        let actual_canon = std::fs::canonicalize(&candidate)
                            .map(strip_windows_verbatim)
                            .map_err(|_| Error::OutOfScope(raw_target.clone()))?;
                        if !actual_canon.starts_with(&canon_root) || actual_canon == canon_root {
                            return Err(Error::OutOfScope(raw_target));
                        }
                        cur_canon = actual_canon;
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        cur_canon = candidate;
                    }
                    Err(_) => {
                        return Err(Error::OutOfScope(raw_target));
                    }
                }
            }
        }
    }

    if !cur_canon.starts_with(&canon_root) || cur_canon == canon_root {
        return Err(Error::OutOfScope(raw_target));
    }

    Ok(cur_canon)
}

/// Resolves an outside target path by canonicalizing its existing ancestors and appending any
/// non-existent tail components without `..`.
pub(crate) fn resolve_outside_path(path: &Path) -> Result<PathBuf, Error> {
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(Error::OutOfScope(path.to_path_buf()));
        }
    }
    resolve_canonical_with_tail(Path::new("."), path)
}

/// Compute the lossless canonical input-path digest (`input-path 1\n`, length-framed OS tag
/// `unix` or `windows`, then length-framed raw path bytes: Unix `OsStr` bytes or Windows
/// UTF-16LE code units).
///
/// # Errors
///
/// Returns [`Error`] if `path` does not exist or cannot be canonicalized.
pub fn input_path_sha256(path: &Path) -> Result<Sha256, Error> {
    let canonical = std::fs::canonicalize(path).map_err(|err| Error::new(path, err.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        Ok(hash_encoded_input_path(
            b"unix",
            canonical.as_os_str().as_bytes(),
        ))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt as _;
        let units: Vec<u16> = canonical.as_os_str().encode_wide().collect();
        let bytes = encode_utf16le_units(&units);
        Ok(hash_encoded_input_path(b"windows", &bytes))
    }
    #[cfg(not(any(unix, windows)))]
    {
        Ok(hash_encoded_input_path(
            b"unix",
            canonical.as_os_str().to_string_lossy().as_bytes(),
        ))
    }
}

#[must_use]
fn hash_encoded_input_path(os_tag: &[u8], path_bytes: &[u8]) -> Sha256 {
    let mut hasher = Sha256Stream::new();
    hasher.update(INPUT_PATH_DOMAIN);
    update_framed(&mut hasher, os_tag);
    update_framed(&mut hasher, path_bytes);
    let hex = hasher.finish();
    Sha256::parse(&hex).unwrap_or_else(|_| unreachable!())
}

fn update_framed(hasher: &mut Sha256Stream, bytes: &[u8]) {
    let prefix = format!("{}:", bytes.len());
    hasher.update(prefix.as_bytes());
    hasher.update(bytes);
}

#[cfg(any(windows, test))]
#[must_use]
fn encode_utf16le_units(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len() * 2);
    for &u in units {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = path.to_str() {
            if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{rest}"));
            }
            if let Some(rest) = s.strip_prefix(r"\\?\") {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

/// Resolve canonical existing ancestors and remaining components of `target` (relative to `base`
/// when `target` is relative).
pub(crate) fn resolve_canonical_with_tail(base: &Path, target: &Path) -> Result<PathBuf, Error> {
    let joined = if target.is_absolute() {
        target.to_path_buf()
    } else {
        base.join(target)
    };

    let mut cur = joined.as_path();
    let mut tail: Vec<OsString> = Vec::new();

    loop {
        match std::fs::canonicalize(cur) {
            Ok(resolved) => {
                let mut resolved = strip_windows_verbatim(resolved);
                for part in tail.into_iter().rev() {
                    if part == OsStr::new(".") {
                        continue;
                    } else if part == OsStr::new("..") {
                        let _ = resolved.pop();
                    } else {
                        resolved.push(part);
                    }
                }
                return Ok(resolved);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if let Some(name) = cur.file_name() {
                    tail.push(name.to_os_string());
                    if let Some(parent) = cur.parent() {
                        cur = parent;
                        continue;
                    }
                }
                return Ok(normalize_lexical(&joined));
            }
            Err(err) => return Err(Error::new(target, err.to_string())),
        }
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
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

/// Resolve the [`GitContext`] of `destination` against `world`.
///
/// - Resolves the canonical target and its existing ancestors.
/// - Sets `under_git = true` if any ancestor of the resolved target contains `.git`.
/// - Sets `ignored_home_state = true` only when `under_git` is `true`, `world.has_company_store()`
///   is `false` (Home preset), the resolved state root is `<canonical_tree_root>/.fieldbook`,
///   `<canonical_tree_root>/.gitignore` passes [`fieldbook_is_ignored`], and the resolved target
///   is contained on whole path components inside that resolved state root (including `.fieldbook/drill`).
///
/// # Errors
///
/// Returns [`Error`] if canonicalizing an existing ancestor or reading an existing `.gitignore`
/// fails with an I/O error.
pub fn git_context(world: &dyn World, destination: &Path) -> Result<GitContext, Error> {
    let resolved_dest = resolve_canonical_with_tail(world.cwd(), destination)?;
    git_context_at(world, &resolved_dest)
}

/// Resolve the [`GitContext`] of `resolved_dest`, a path the caller has already resolved, as
/// [`git_context`] does but without resolving it again.
///
/// A caller that is about to replace the last component (the drill folder, which a reset
/// removes and creates again) passes the place the write will land, not where a symlink
/// standing there now points.
///
/// # Errors
///
/// Returns [`Error`] if canonicalizing an existing ancestor of the tree or state root, or
/// reading an existing `.gitignore`, fails with an I/O error.
pub fn git_context_at(world: &dyn World, resolved_dest: &Path) -> Result<GitContext, Error> {
    let under_git = resolved_dest
        .ancestors()
        .any(|anc| std::fs::symlink_metadata(anc.join(".git")).is_ok());

    if !under_git || world.has_company_store() {
        return Ok(GitContext {
            under_git,
            ignored_home_state: false,
        });
    }

    let canonical_tree_root = resolve_canonical_with_tail(world.cwd(), world.tree_root())?;
    let canonical_state_dir = resolve_canonical_with_tail(world.cwd(), world.state_dir())?;
    let expected_home_state = canonical_tree_root.join(".fieldbook");

    if canonical_state_dir != expected_home_state {
        return Ok(GitContext {
            under_git: true,
            ignored_home_state: false,
        });
    }

    if !resolved_dest.starts_with(&canonical_state_dir) {
        return Ok(GitContext {
            under_git: true,
            ignored_home_state: false,
        });
    }

    let gitignore_path = canonical_tree_root.join(".gitignore");
    let ignore_text = match std::fs::read_to_string(&gitignore_path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(GitContext {
                under_git: true,
                ignored_home_state: false,
            });
        }
        Err(err) => return Err(Error::new(&gitignore_path, err.to_string())),
    };

    let ignored_home_state = fieldbook_is_ignored(&ignore_text);
    Ok(GitContext {
        under_git: true,
        ignored_home_state,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fieldbook_core::CivilDate;
    use fieldbook_core::audit::{
        LabelSet, Now, OperationIntent, OperationKey, Principal, RecordRef, Verb, Via, Word,
        WriteFile, WriteSet, request_sha256,
    };
    use fieldbook_core::check::Tree;
    use fieldbook_core::egress::Allowed;

    use crate::StoreLease;
    use crate::io::{Audited, Disk};

    struct TestDiskWorld {
        disk: Disk,
        company_store: bool,
    }

    impl TestDiskWorld {
        fn new(root: &Path) -> Self {
            let state_dir = root.join(".fieldbook");
            Self {
                disk: Disk::new(Roots::at_home(root, &state_dir)),
                company_store: false,
            }
        }
    }

    impl World for TestDiskWorld {
        fn read_tree(&self) -> Result<Tree, Error> {
            Ok(Tree::new())
        }

        fn write_lease(&self) -> Result<StoreLease, Error> {
            self.disk.write_lease()
        }

        fn read_tree_under(&self, _lease: &StoreLease) -> Result<Tree, Error> {
            Ok(Tree::new())
        }

        fn read_file(&self, path: &Path) -> Result<Option<Vec<u8>>, Error> {
            self.disk.read_file(path)
        }

        fn write_file(
            &self,
            audited: &Audited,
            path: &Path,
            bytes: &[u8],
        ) -> Result<Sha256, Error> {
            self.disk.write_file(audited, path, bytes)
        }

        fn write_outside(
            &self,
            allowed: &Allowed,
            audited: &Audited,
            path: &Path,
            bytes: &[u8],
        ) -> Result<Sha256, Error> {
            self.disk.write_outside(allowed, audited, path, bytes)
        }

        fn has_company_store(&self) -> bool {
            self.company_store
        }

        fn stdin_is_terminal(&self) -> bool {
            false
        }

        fn read_line(&self) -> String {
            String::new()
        }

        fn prompt(&self, _flag: &str) -> Result<(), Error> {
            Ok(())
        }

        fn today(&self) -> CivilDate {
            CivilDate::from_ymd(2026, 3, 1).unwrap_or_else(|e| panic!("{e}"))
        }

        fn now(&self) -> Now {
            Now::new(self.today(), 43_200).unwrap_or_else(|e| panic!("{e}"))
        }

        fn principal(&self) -> Principal {
            Principal::local()
        }

        fn cwd(&self) -> &Path {
            self.disk.cwd()
        }

        fn tree_root(&self) -> &Path {
            self.disk.tree_root()
        }

        fn state_dir(&self) -> &Path {
            self.disk.state_dir()
        }

        fn place(&self, path: &Path) -> fieldbook_core::labels::PlaceFacts {
            self.disk.place(path)
        }

        fn support_facts(&self) -> fieldbook_core::manifest::SupportFacts {
            self.disk.support_facts()
        }

        fn reset_drill(&self, audited: &Audited) -> Result<(), Error> {
            self.disk.reset_drill(audited)
        }

        fn remove_drill(&self, audited: &Audited) -> Result<(), Error> {
            self.disk.remove_drill(audited)
        }

        fn read_maintenance(&self) -> Result<String, Error> {
            self.disk.read_maintenance()
        }

        fn read_state_summary(
            &self,
            today: fieldbook_core::CivilDate,
        ) -> Result<fieldbook_core::status::StateSummary, Error> {
            self.disk.read_state_summary(today)
        }

        fn store_id(&self) -> &'static str {
            self.disk.store_id()
        }
    }

    #[test]
    fn lossless_input_path_encoding_preserves_non_utf8_and_surrogates() {
        let unix_a = hash_encoded_input_path(b"unix", b"/tmp/a\xff\xfe.txt");
        let unix_b = hash_encoded_input_path(b"unix", b"/tmp/a\xff\xfd.txt");
        assert_ne!(
            unix_a, unix_b,
            "distinct non-UTF-8 Unix byte sequences must not collide"
        );

        let win_a = encode_utf16le_units(&[0x0043, 0x003a, 0x005c, 0xd800, 0x0061]);
        let win_b = encode_utf16le_units(&[0x0043, 0x003a, 0x005c, 0xd801, 0x0061]);
        let hash_win_a = hash_encoded_input_path(b"windows", &win_a);
        let hash_win_b = hash_encoded_input_path(b"windows", &win_b);
        assert_ne!(
            hash_win_a, hash_win_b,
            "distinct unpaired UTF-16LE surrogates must not collide"
        );
        assert_ne!(
            hash_encoded_input_path(b"unix", &win_a),
            hash_encoded_input_path(b"windows", &win_a),
            "OS tag must separate unix and windows digests"
        );
    }

    #[test]
    fn input_path_sha256_canonicalizes_existing_file() {
        let tmp = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let world = TestDiskWorld::new(tmp.path());
        let lease = world.write_lease().unwrap_or_else(|e| panic!("{e}"));
        let mut journal = crate::io::state::open(&world, world.state_dir(), Via::Cli)
            .unwrap_or_else(|e| panic!("{e}"));
        let intent = OperationIntent {
            schema: 1,
            key: OperationKey::new(Verb::parse("add").unwrap(), Sha256::digest(b"subject")),
            request_sha256: request_sha256(&[("req", b"1")]).unwrap(),
            allocated: vec![RecordRef::parse("corpus/S-0001").unwrap()],
            allocated_store_uid: None,
            planned_on: world.today(),
        };
        let ws = WriteSet {
            labels: LabelSet::public(),
            files: vec![WriteFile::new(
                "corpus/sources/public/S-0001-v1.txt",
                Sha256::digest(b"hello\n").as_str().to_owned(),
            )],
            affected: vec![RecordRef::parse("corpus/S-0001").unwrap()],
        };
        let audited = journal
            .begin(&lease, &intent, &ws)
            .unwrap_or_else(|e| panic!("{e}"));

        let file_path = tmp.path().join("corpus/sources/public/S-0001-v1.txt");
        world
            .write_file(&audited, &file_path, b"hello\n")
            .unwrap_or_else(|e| panic!("{e}"));
        journal
            .end(audited, Word::new_static("ok"))
            .unwrap_or_else(|e| panic!("{e}"));

        let dot_path = tmp
            .path()
            .join("corpus/sources/public")
            .join(".")
            .join("S-0001-v1.txt");
        let d1 = input_path_sha256(&file_path).unwrap_or_else(|e| panic!("{e}"));
        let d2 = input_path_sha256(&dot_path).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(d1, d2);
    }

    fn has_git_ancestor(path: &Path) -> bool {
        path.ancestors()
            .any(|dir| dir.join(".git").symlink_metadata().is_ok())
    }

    fn resolve_temp_dir(path: &Path, working_dir: &Path) -> std::io::Result<PathBuf> {
        let candidate = if path.as_os_str().is_empty() {
            working_dir.to_path_buf()
        } else if path.is_relative() {
            working_dir.join(path)
        } else {
            path.to_path_buf()
        };
        candidate.canonicalize()
    }

    fn outside_git_tempdir_for(
        temp_dir: &Path,
        working_dir: &Path,
        fallback_dir: Option<&Path>,
    ) -> std::io::Result<tempfile::TempDir> {
        let parent = resolve_temp_dir(temp_dir, working_dir)?;
        if !has_git_ancestor(&parent) {
            return tempfile::tempdir_in(parent);
        }
        let Some(fallback) = fallback_dir.filter(|dir| !dir.as_os_str().is_empty()) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "fallback directory outside Git is unavailable",
            ));
        };
        let fallback_parent = resolve_temp_dir(fallback, working_dir)?;
        if has_git_ancestor(&fallback_parent) {
            return Err(std::io::Error::other(
                "fallback directory is also inside Git",
            ));
        }
        tempfile::tempdir_in(fallback_parent)
    }

    fn outside_git_tempdir() -> std::io::Result<tempfile::TempDir> {
        let temp_dir = std::env::temp_dir();
        let home_dir = std::env::home_dir();
        outside_git_tempdir_for(&temp_dir, Path::new("."), home_dir.as_deref())
    }

    fn write_git_marker(root: &Path, rel_path: &str, bytes: &[u8]) {
        // Write fixture markers through the audited store writer so `io/`
        // retains zero raw directory or file creation calls.
        let world = TestDiskWorld::new(root);
        let lease = world.write_lease().unwrap_or_else(|e| panic!("{e}"));
        let mut journal = crate::io::state::open(&world, world.state_dir(), Via::Cli)
            .unwrap_or_else(|e| panic!("{e}"));
        let intent = OperationIntent {
            schema: 1,
            key: OperationKey::new(
                Verb::parse("add").unwrap(),
                Sha256::digest(b"fixture-git-mark"),
            ),
            request_sha256: request_sha256(&[("req", bytes)]).unwrap(),
            allocated: vec![RecordRef::parse("corpus/S-0001").unwrap()],
            allocated_store_uid: None,
            planned_on: world.today(),
        };
        let ws = WriteSet {
            labels: LabelSet::public(),
            files: vec![WriteFile::new(
                "corpus/sources/public/S-0001-v1.txt",
                Sha256::digest(bytes).as_str().to_owned(),
            )],
            affected: vec![RecordRef::parse("corpus/S-0001").unwrap()],
        };
        let audited = journal
            .begin(&lease, &intent, &ws)
            .unwrap_or_else(|e| panic!("{e}"));
        world
            .write_file(&audited, &root.join(rel_path), bytes)
            .unwrap_or_else(|e| panic!("{e}"));
        drop(audited);
    }

    #[test]
    fn outside_git_fixture_parent_handles_clean_empty_and_git_marked_temps() {
        let base = outside_git_tempdir().expect("base fixture directory outside Git");
        let clean_tmp = tempfile::tempdir_in(base.path()).expect("clean temp");
        let working_outside = tempfile::tempdir_in(base.path()).expect("working outside");
        let rel_tmp = tempfile::tempdir_in(working_outside.path()).expect("relative temp");
        let rel_name = Path::new(rel_tmp.path().file_name().expect("relative temp name"));
        let fallback_home = tempfile::tempdir_in(base.path()).expect("fallback home");
        let git_checkout = tempfile::tempdir_in(base.path()).expect("git checkout");
        let git_nested_tmp = tempfile::tempdir_in(git_checkout.path()).expect("nested git temp");
        let git_worktree = tempfile::tempdir_in(base.path()).expect("git worktree");
        let git_worktree_tmp =
            tempfile::tempdir_in(git_worktree.path()).expect("nested git worktree temp");

        write_git_marker(git_checkout.path(), ".git/HEAD", b"ref: refs/heads/main\n");
        write_git_marker(git_worktree.path(), ".git", b"gitdir: /example/worktree\n");

        let canon_clean = clean_tmp.path().canonicalize().expect("clean temp");
        let canon_working = working_outside
            .path()
            .canonicalize()
            .expect("working outside");
        let canon_rel = rel_tmp.path().canonicalize().expect("relative temp");
        let canon_fallback = fallback_home.path().canonicalize().expect("fallback home");

        // Clean temporary parent outside Git stays in the temporary parent.
        let from_clean = outside_git_tempdir_for(
            clean_tmp.path(),
            working_outside.path(),
            Some(fallback_home.path()),
        )
        .expect("clean temp fixture");
        assert!(
            from_clean
                .path()
                .canonicalize()
                .expect("clean fixture path")
                .starts_with(&canon_clean)
        );
        let world_clean = TestDiskWorld::new(from_clean.path());
        assert_eq!(
            git_context(&world_clean, &from_clean.path().join(".fieldbook/state"))
                .unwrap_or_else(|e| panic!("{e}")),
            GitContext::outside()
        );

        // Empty TMPDIR resolves relative to the working directory when outside Git.
        let from_empty_outside =
            outside_git_tempdir_for(Path::new(""), working_outside.path(), None)
                .expect("empty TMPDIR outside Git");
        assert!(
            from_empty_outside
                .path()
                .canonicalize()
                .expect("empty TMPDIR fixture path")
                .starts_with(&canon_working)
        );
        let world_empty = TestDiskWorld::new(from_empty_outside.path());
        assert_eq!(
            git_context(
                &world_empty,
                &from_empty_outside.path().join(".fieldbook/state")
            )
            .unwrap_or_else(|e| panic!("{e}")),
            GitContext::outside()
        );

        // Relative TMPDIR resolves relative to the working directory.
        let from_relative = outside_git_tempdir_for(rel_name, working_outside.path(), None)
            .expect("relative TMPDIR outside Git");
        assert!(
            from_relative
                .path()
                .canonicalize()
                .expect("relative fixture path")
                .starts_with(&canon_rel)
        );

        // Empty TMPDIR inside a Git checkout falls back to the writable home outside Git.
        let from_empty_in_git = outside_git_tempdir_for(
            Path::new(""),
            git_nested_tmp.path(),
            Some(fallback_home.path()),
        )
        .expect("empty TMPDIR inside Git falls back");
        assert!(
            from_empty_in_git
                .path()
                .canonicalize()
                .expect("empty-in-Git fallback path")
                .starts_with(&canon_fallback)
        );

        // Git-marked temporary parents (directory and worktree file layouts, direct and nested)
        // fall back to the home outside Git.
        for marked in [
            git_checkout.path(),
            git_nested_tmp.path(),
            git_worktree.path(),
            git_worktree_tmp.path(),
        ] {
            let from_git =
                outside_git_tempdir_for(marked, working_outside.path(), Some(fallback_home.path()))
                    .expect("Git-marked temp falls back");
            assert!(
                from_git
                    .path()
                    .canonicalize()
                    .expect("Git-marked fallback path")
                    .starts_with(&canon_fallback)
            );
            let world_git = TestDiskWorld::new(from_git.path());
            assert_eq!(
                git_context(&world_git, &from_git.path().join(".fieldbook/state"))
                    .unwrap_or_else(|e| panic!("{e}")),
                GitContext::outside()
            );
        }

        // Symlinked temporary parent targeting a Git checkout also falls back outside Git.
        #[cfg(unix)]
        {
            let link_tmp = base.path().join("link-to-git-tmp");
            std::os::unix::fs::symlink(git_nested_tmp.path(), &link_tmp)
                .unwrap_or_else(|e| panic!("{e}"));
            let from_link = outside_git_tempdir_for(
                &link_tmp,
                working_outside.path(),
                Some(fallback_home.path()),
            )
            .expect("symlinked Git-marked temp falls back");
            assert!(
                from_link
                    .path()
                    .canonicalize()
                    .expect("symlinked fallback path")
                    .starts_with(&canon_fallback)
            );
        }

        // Missing, empty, or Git-marked fallback fails explicitly rather than placing the fixture inside Git.
        assert!(
            outside_git_tempdir_for(git_nested_tmp.path(), working_outside.path(), None).is_err()
        );
        assert!(
            outside_git_tempdir_for(
                git_nested_tmp.path(),
                working_outside.path(),
                Some(Path::new(""))
            )
            .is_err()
        );
        assert!(
            outside_git_tempdir_for(
                git_nested_tmp.path(),
                working_outside.path(),
                Some(git_checkout.path())
            )
            .is_err()
        );
    }

    #[test]
    fn git_context_checks_containment_prefix_ignore_and_sibling() {
        // The first assertion needs a real path outside Git, even when the
        // runner places its temporary directory inside a checkout or sets an
        // empty TMPDIR while running from an unpacked source archive.
        let tmp = outside_git_tempdir().expect("private fixture directory");
        let mut world = TestDiskWorld::new(tmp.path());
        let lease = world.write_lease().unwrap_or_else(|e| panic!("{e}"));
        let mut journal = crate::io::state::open(&world, world.state_dir(), Via::Cli)
            .unwrap_or_else(|e| panic!("{e}"));

        // Outside Git initially.
        let ctx_outside = git_context(&world, &tmp.path().join(".fieldbook/reports/last-add.json"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ctx_outside, GitContext::outside());

        // Create .git marker file and .gitignore inside corpus root using a store write token.
        let intent = OperationIntent {
            schema: 1,
            key: OperationKey::new(Verb::parse("add").unwrap(), Sha256::digest(b"git-test")),
            request_sha256: request_sha256(&[("req", b"2")]).unwrap(),
            allocated: vec![RecordRef::parse("corpus/S-0001").unwrap()],
            allocated_store_uid: None,
            planned_on: world.today(),
        };
        let ws = WriteSet {
            labels: LabelSet::public(),
            files: vec![WriteFile::new(
                "corpus/sources/public/S-0001-v1.txt",
                Sha256::digest(b".fieldbook/\n").as_str().to_owned(),
            )],
            affected: vec![RecordRef::parse("corpus/S-0001").unwrap()],
        };
        let audited = journal
            .begin(&lease, &intent, &ws)
            .unwrap_or_else(|e| panic!("{e}"));
        world
            .write_file(
                &audited,
                &tmp.path().join(".git/HEAD"),
                b"ref: refs/heads/main\n",
            )
            .unwrap_or_else(|e| panic!("{e}"));

        // Under Git, but .gitignore is missing -> unignored State.
        let ctx_unignored =
            git_context(&world, &tmp.path().join(".fieldbook/reports/last-add.json"))
                .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ctx_unignored, GitContext::in_git());

        // Write .gitignore ignoring .fieldbook/.
        world
            .write_file(&audited, &tmp.path().join(".gitignore"), b".fieldbook/\n")
            .unwrap_or_else(|e| panic!("{e}"));
        drop(audited);

        // Canonical containment inside .fieldbook and .fieldbook/drill.
        let ctx_state = git_context(&world, &tmp.path().join(".fieldbook/reports/last-add.json"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ctx_state, GitContext::ignored_home_state());

        let ctx_drill = git_context(&world, &tmp.path().join(".fieldbook/drill/corpus"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ctx_drill, GitContext::ignored_home_state());

        // False prefix match (.fieldbook-other) must not be treated as ignored_home_state.
        let ctx_prefix = git_context(&world, &tmp.path().join(".fieldbook-other/file.txt"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ctx_prefix, GitContext::in_git());

        // Sibling target outside .fieldbook.
        let ctx_sibling = git_context(&world, &tmp.path().join("corpus/pages/fnd/a.md"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ctx_sibling, GitContext::in_git());

        // Laptop / company store never grants ignored_home_state.
        world.company_store = true;
        let ctx_laptop = git_context(&world, &tmp.path().join(".fieldbook/reports/last-add.json"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ctx_laptop, GitContext::in_git());

        // Custom state folder outside <tree_root>/.fieldbook never grants ignored_home_state.
        world.company_store = false;
        world.disk = Disk::new(Roots::at_home(tmp.path(), &tmp.path().join("custom-state")));
        let ctx_custom = git_context(
            &world,
            &tmp.path().join("custom-state/reports/last-add.json"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ctx_custom, GitContext::in_git());
    }
}
