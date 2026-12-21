//! Git adapter tests against real temporary repositories.

use std::path::Path;
use std::process::Command;

use quality_scope_adapter_git::{ChangeSet, ChangeStatus, GitError, GitRepository};

struct Repo {
    dir: tempfile::TempDir,
}

impl Repo {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = Self { dir };
        repo.git(&["init", "-q"]);
        repo.git(&["config", "user.name", "Quality Scope Test"]);
        repo.git(&["config", "user.email", "quality-scope@example.invalid"]);
        // Keep line counts identical on every platform.
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(self.path())
            .args(args)
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn write(&self, relative: &str, contents: &[u8]) {
        let path = self.path().join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, contents).expect("write file");
    }

    fn remove(&self, relative: &str) {
        std::fs::remove_file(self.path().join(relative)).expect("remove file");
    }

    fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-qm", message]);
        self.git(&["rev-parse", "HEAD"])
    }
}

fn discover(repo: &Repo) -> GitRepository {
    GitRepository::discover(repo.path()).expect("discover")
}

fn find<'a>(changes: &'a ChangeSet, path: &str) -> &'a quality_scope_adapter_git::ChangedFile {
    changes
        .files
        .iter()
        .find(|file| file.path == path || file.previous_path.as_deref() == Some(path))
        .unwrap_or_else(|| panic!("no changed file for {path}; got {:?}", changes.files))
}

#[test]
fn detects_add_modify_delete_rename_and_binary() {
    let repo = Repo::new();
    repo.write("src/keep.txt", b"a\nb\nc\n");
    repo.write("src/old.txt", b"x\ny\n");
    repo.write("src/remove.txt", b"gone\n");
    repo.write("src/data.bin", &[0, 1, 2, 3]);
    let base = repo.commit("base");

    repo.write("src/keep.txt", b"a\nb\nc\nd\n");
    repo.git(&["mv", "src/old.txt", "src/new.txt"]);
    repo.remove("src/remove.txt");
    repo.write("src/data.bin", &[0, 1, 2, 4, 5]);
    repo.write("docs/added.txt", b"new\n");
    let head = repo.commit("head");

    let changes = discover(&repo).diff(&base, &head).expect("diff");
    assert_eq!(changes.base_sha, base);
    assert_eq!(changes.head_sha, head);
    assert_eq!(changes.changed_files(), 5);

    let keep = find(&changes, "src/keep.txt");
    assert_eq!(keep.status, ChangeStatus::Modified);
    assert_eq!(keep.added_lines, Some(1));
    assert_eq!(keep.deleted_lines, Some(0));

    let renamed = find(&changes, "src/new.txt");
    assert_eq!(renamed.status, ChangeStatus::Renamed);
    assert_eq!(renamed.previous_path.as_deref(), Some("src/old.txt"));
    let endpoints = renamed.endpoints();
    assert_eq!(endpoints.len(), 2);
    assert_eq!(endpoints[0].path, "src/old.txt");
    assert_eq!(endpoints[1].path, "src/new.txt");

    let deleted = find(&changes, "src/remove.txt");
    assert_eq!(deleted.status, ChangeStatus::Deleted);
    assert_eq!(deleted.deleted_lines, Some(1));

    let added = find(&changes, "docs/added.txt");
    assert_eq!(added.status, ChangeStatus::Added);
    assert_eq!(added.added_lines, Some(1));

    assert_eq!(changes.binary_files, vec!["src/data.bin".to_string()]);
    assert!(!changes.line_counts_complete());
    assert_eq!(changes.added_lines, 2);
    assert_eq!(changes.deleted_lines, 1);
}

#[test]
fn empty_diff_between_identical_commits() {
    let repo = Repo::new();
    repo.write("a.txt", b"a\n");
    let head = repo.commit("base");
    let changes = discover(&repo).diff(&head, &head).expect("diff");
    assert!(changes.files.is_empty());
    assert_eq!(changes.added_lines, 0);
    assert_eq!(changes.deleted_lines, 0);
}

#[test]
fn handles_spaces_and_unicode_paths() {
    let repo = Repo::new();
    repo.write("base.txt", b"base\n");
    let base = repo.commit("base");
    repo.write("docs/日本語 ファイル.md", b"hello\n");
    repo.write("docs/with space.txt", b"hello\n");
    let head = repo.commit("head");

    let changes = discover(&repo).diff(&base, &head).expect("diff");
    assert_eq!(changes.changed_files(), 2);
    let paths: Vec<&str> = changes.files.iter().map(|f| f.path.as_str()).collect();
    assert!(paths.contains(&"docs/日本語 ファイル.md"));
    assert!(paths.contains(&"docs/with space.txt"));
}

#[test]
fn unknown_commit_is_an_error() {
    let repo = Repo::new();
    repo.write("a.txt", b"a\n");
    let head = repo.commit("base");
    let err = discover(&repo)
        .diff(&head, "0123456789abcdef0123456789abcdef01234567")
        .expect_err("unknown commit");
    assert!(matches!(err, GitError::CommitNotFound { .. }), "{err:?}");
}

#[test]
fn non_repository_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let err = GitRepository::discover(dir.path()).expect_err("not a repo");
    assert!(
        matches!(err, GitError::RepositoryNotFound { .. }),
        "{err:?}"
    );
}

#[test]
fn revision_starting_with_dash_is_rejected() {
    let repo = Repo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    let err = discover(&repo)
        .resolve_commit("--output=/tmp/pwn")
        .expect_err("option-like rev");
    assert!(matches!(err, GitError::CommitNotFound { .. }), "{err:?}");
}

#[test]
fn is_ancestor_covers_ancestor_descendant_same_and_unrelated() {
    let repo = Repo::new();
    repo.write("a.txt", b"a\n");
    let first = repo.commit("first");
    repo.write("a.txt", b"b\n");
    let second = repo.commit("second");
    let git = discover(&repo);

    assert!(git.is_ancestor(&first, &second).unwrap());
    assert!(!git.is_ancestor(&second, &first).unwrap());
    assert!(git.is_ancestor(&first, &first).unwrap());

    // A root commit with no parent is unrelated to both.
    let tree = repo.git(&["rev-parse", &format!("{first}^{{tree}}")]);
    let unrelated = repo.git(&["commit-tree", &tree, "-m", "unrelated"]);
    assert!(!git.is_ancestor(&unrelated, &second).unwrap());
    assert!(!git.is_ancestor(&second, &unrelated).unwrap());
}
