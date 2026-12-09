//! CLI integration tests for `fieldbook cite-check` (`handoff-cite-check` step 9).

#![expect(
    clippy::disallowed_methods,
    reason = "CLI integration tests read/write temporary fixture directories"
)]

mod support;

use std::path::{Path, PathBuf};

use fieldbook::{Audited, PlaceFacts, SupportFacts, World, WorldError};
use fieldbook_core::audit::{Now, Principal, Sha256};
use fieldbook_core::check::Tree;
use fieldbook_core::date::CivilDate;
use fieldbook_core::egress::Allowed;
use fieldbook_core::policy::{EffectivePolicy, WriterFacts};
use support::world::TestWorld;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture_copy() -> tempfile::TempDir {
    support::temp_copy(&repo_root().join("tests/fixtures/corpus-mini"))
}

struct StdinWorld {
    inner: TestWorld,
    stdin_bytes: Vec<u8>,
}

impl World for StdinWorld {
    fn read_tree(&self) -> Result<Tree, WorldError> {
        self.inner.read_tree()
    }
    fn write_lease(&self) -> Result<fieldbook::io::StoreLease, WorldError> {
        self.inner.write_lease()
    }
    fn read_tree_under(&self, lease: &fieldbook::io::StoreLease) -> Result<Tree, WorldError> {
        self.inner.read_tree_under(lease)
    }
    fn read_file(&self, path: &Path) -> Result<Option<Vec<u8>>, WorldError> {
        self.inner.read_file(path)
    }
    fn write_file(
        &self,
        audited: &Audited,
        path: &Path,
        bytes: &[u8],
    ) -> Result<Sha256, WorldError> {
        self.inner.write_file(audited, path, bytes)
    }
    fn write_outside(
        &self,
        allowed: &Allowed,
        audited: &Audited,
        path: &Path,
        bytes: &[u8],
    ) -> Result<Sha256, WorldError> {
        self.inner.write_outside(allowed, audited, path, bytes)
    }
    fn has_company_store(&self) -> bool {
        self.inner.has_company_store()
    }
    fn today(&self) -> CivilDate {
        self.inner.today()
    }
    fn now(&self) -> Now {
        self.inner.now()
    }
    fn principal(&self) -> Principal {
        self.inner.principal()
    }
    fn cwd(&self) -> &Path {
        self.inner.cwd()
    }
    fn tree_root(&self) -> &Path {
        self.inner.tree_root()
    }
    fn state_dir(&self) -> &Path {
        self.inner.state_dir()
    }
    fn stdin_is_terminal(&self) -> bool {
        false
    }
    fn read_line(&self) -> String {
        String::new()
    }
    fn read_stdin(&self, max_bytes: usize) -> Result<Vec<u8>, WorldError> {
        let take = self.stdin_bytes.len().min(max_bytes + 1);
        Ok(self.stdin_bytes[..take].to_vec())
    }
    fn prompt(&self, flag: &str) -> Result<(), WorldError> {
        self.inner.prompt(flag)
    }
    fn place(&self, path: &Path) -> PlaceFacts {
        self.inner.place(path)
    }
    fn support_facts(&self) -> SupportFacts {
        self.inner.support_facts()
    }
    fn reset_drill(&self, audited: &Audited) -> Result<(), WorldError> {
        self.inner.reset_drill(audited)
    }
    fn remove_drill(&self, audited: &Audited) -> Result<(), WorldError> {
        self.inner.remove_drill(audited)
    }
    fn store_id(&self) -> &'static str {
        self.inner.store_id()
    }
    fn effective_policy(&self) -> EffectivePolicy {
        self.inner.effective_policy()
    }
    fn program_data(&self) -> Option<PathBuf> {
        self.inner.program_data()
    }
    fn writers(&self, path: &Path) -> WriterFacts {
        self.inner.writers(path)
    }
    fn read_maintenance(&self) -> Result<String, WorldError> {
        self.inner.read_maintenance()
    }
    fn read_state_summary(
        &self,
        today: CivilDate,
    ) -> Result<fieldbook_core::status::StateSummary, WorldError> {
        self.inner.read_state_summary(today)
    }
}

fn snapshot_dir(root: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut map = std::collections::BTreeMap::new();
    fn walk(base: &Path, dir: &Path, map: &mut std::collections::BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir: {e}")) {
            let entry = entry.unwrap_or_else(|e| panic!("entry: {e}"));
            let p = entry.path();
            if p.is_dir() {
                walk(base, &p, map);
            } else if p.is_file() {
                let rel = p
                    .strip_prefix(base)
                    .unwrap_or_else(|e| panic!("strip: {e}"))
                    .to_string_lossy()
                    .replace('\\', "/");
                map.insert(
                    rel,
                    std::fs::read(&p).unwrap_or_else(|e| panic!("read: {e}")),
                );
            }
        }
    }
    walk(root, root, &mut map);
    map
}

// control: HG-05
#[test]
fn one_good_and_one_broken_prints_1_of_2_and_exits_1() {
    let tmp = fixture_copy();
    let world = TestWorld::new(tmp.path());
    let answer = repo_root().join("tests/fixtures/handoff/answer-mixed.txt");
    let args = vec![
        "cite-check".to_owned(),
        answer.to_string_lossy().into_owned(),
    ];
    let out = fieldbook::run(&args, &world);
    assert_eq!(out.code, 1, "stderr: {}", out.stderr);
    assert!(out.stdout.contains("FB0701"), "stdout: {}", out.stdout);
    assert!(
        out.stdout.contains("1 of 2 citations do not resolve"),
        "stdout: {}",
        out.stdout
    );
}

#[test]
fn standard_input_dash_is_read() {
    let tmp = fixture_copy();
    let world = StdinWorld {
        inner: TestWorld::new(tmp.path()),
        stdin_bytes: format!("{}\n", fieldbook_core::strings::abstention()).into_bytes(),
    };
    let args = vec!["cite-check".to_owned(), "-".to_owned()];
    let out = fieldbook::run(&args, &world);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
}

#[test]
fn empty_input_is_a_usage_error() {
    let tmp = fixture_copy();
    let empty = tmp.path().join("empty.txt");
    std::fs::write(&empty, "").expect("write empty");
    let world = TestWorld::new(tmp.path());
    let args = vec![
        "cite-check".to_owned(),
        empty.to_string_lossy().into_owned(),
    ];
    let out = fieldbook::run(&args, &world);
    assert_eq!(out.code, 2);
}

#[test]
fn input_over_1_mib_is_a_usage_error() {
    let tmp = fixture_copy();
    let big = tmp.path().join("big.txt");
    std::fs::write(&big, vec![b'a'; 1024 * 1024 + 1]).expect("write big");
    let world = TestWorld::new(tmp.path());
    let args = vec!["cite-check".to_owned(), big.to_string_lossy().into_owned()];
    let out = fieldbook::run(&args, &world);
    assert_eq!(out.code, 2);
}

#[test]
fn json_matches_the_golden() {
    let tmp = fixture_copy();
    let world = TestWorld::new(tmp.path());
    let answer = repo_root().join("tests/fixtures/handoff/answer-mixed.txt");
    let args = vec![
        "cite-check".to_owned(),
        answer.to_string_lossy().into_owned(),
        "--json".to_owned(),
    ];
    let out = fieldbook::run(&args, &world);
    assert_eq!(out.code, 1, "stderr: {}", out.stderr);
    let golden = std::fs::read_to_string(repo_root().join("tests/golden/json/cite-check.json"))
        .expect("read golden");
    assert_eq!(out.stdout, golden);
}

#[test]
fn the_command_writes_no_file() {
    let tmp = fixture_copy();
    let before = snapshot_dir(tmp.path());
    let world = TestWorld::new(tmp.path());
    let answer = repo_root().join("tests/fixtures/handoff/answer-mixed.txt");
    let args = vec![
        "cite-check".to_owned(),
        answer.to_string_lossy().into_owned(),
    ];
    let _ = fieldbook::run(&args, &world);
    let after = snapshot_dir(tmp.path());
    assert_eq!(before, after, "cite-check must not write any file");
}

#[test]
fn answer_text_is_printed_not_run() {
    let tmp = fixture_copy();
    let marker = tmp.path().join("should-not-exist");
    let answer = tmp.path().join("shell.txt");
    std::fs::write(
        &answer,
        format!(
            "$(touch {}) `touch {}` [@S-0001-v1, sec. 1].\n",
            marker.display(),
            marker.display()
        ),
    )
    .expect("write shell.txt");
    let world = TestWorld::new(tmp.path());
    let args = vec![
        "cite-check".to_owned(),
        answer.to_string_lossy().into_owned(),
    ];
    let out = fieldbook::run(&args, &world);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(!marker.exists(), "answer text must never be executed");
}

#[cfg(feature = "test-hooks")]
#[test]
fn a_closed_policy_is_fb0413_and_prints_no_report() {
    let tmp = fixture_copy();
    let policy_dir = tempfile::tempdir().expect("policy tempdir");
    let bad_policy = repo_root().join("tests/fixtures/policy/policy-bad.toml");
    let policy_path = policy_dir.path().join("policy-bad.toml");
    std::fs::copy(&bad_policy, &policy_path).expect("copy policy-bad.toml");
    let world = TestWorld::new(tmp.path());
    let answer = repo_root().join("tests/fixtures/handoff/answer-mixed.txt");
    let args = vec![
        "--policy".to_owned(),
        policy_path.to_string_lossy().into_owned(),
        "cite-check".to_owned(),
        answer.to_string_lossy().into_owned(),
    ];
    let out = fieldbook::run(&args, &world);
    assert_eq!(out.code, 2, "stderr: {}", out.stderr);
    assert!(
        out.stdout.is_empty(),
        "expected empty stdout, got: {}",
        out.stdout
    );
    assert!(
        out.stderr.contains("FB0413"),
        "expected FB0413 in stderr: {}",
        out.stderr
    );
}
