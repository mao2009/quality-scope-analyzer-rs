//! Read-only Git adapter.
//!
//! Only inspection commands are run (`rev-parse`, `diff`). The adapter never
//! checks out, resets, cleans or otherwise touches the user's working tree,
//! and sets `GIT_OPTIONAL_LOCKS=0` so even the index is not refreshed.
//!
//! Parsing uses NUL-delimited output (`-z`) so spaces, quotes, tabs and
//! Unicode in paths survive. Non-UTF-8 paths are rejected explicitly rather
//! than lossily converted. Binary files are reported with unknown line
//! counts; they are never treated as zero-line changes.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum GitError {
    #[error("not a Git repository at {path}: {message}")]
    RepositoryNotFound { path: PathBuf, message: String },
    #[error("git command failed ({command}): {message}")]
    CommandFailed { command: String, message: String },
    #[error("commit not found: {rev} ({message})")]
    CommitNotFound { rev: String, message: String },
    #[error("unsupported or malformed Git diff output: {0}")]
    MalformedDiff(String),
    #[error("non-UTF-8 Git output is not supported: {0}")]
    NonUtf8(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
}

impl ChangeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Modified => "modified",
            Self::Deleted => "deleted",
            Self::Renamed => "renamed",
            Self::Copied => "copied",
            Self::TypeChanged => "type_changed",
        }
    }
}

/// One path affected by a change, with the role it played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointRole {
    Added,
    Modified,
    Deleted,
    RenamedFrom,
    RenamedTo,
    CopiedTo,
    TypeChanged,
}

impl fmt::Display for EndpointRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Added => "added",
            Self::Modified => "modified",
            Self::Deleted => "deleted",
            Self::RenamedFrom => "rename source",
            Self::RenamedTo => "rename destination",
            Self::CopiedTo => "copy destination",
            Self::TypeChanged => "type changed",
        };
        f.write_str(text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathEndpoint<'a> {
    pub path: &'a str,
    pub role: EndpointRole,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub status: ChangeStatus,
    /// New path, or the only path for added/modified/deleted/type-changed.
    pub path: String,
    /// Source path for renames (and copies, when Git reports one).
    pub previous_path: Option<String>,
    /// `None` for binary files.
    pub added_lines: Option<u64>,
    /// `None` for binary files.
    pub deleted_lines: Option<u64>,
}

impl ChangedFile {
    pub fn is_binary(&self) -> bool {
        self.added_lines.is_none() || self.deleted_lines.is_none()
    }

    /// Every path this change touches for scope validation.
    ///
    /// Renames validate both endpoints. Copies validate only the destination:
    /// the source is read, not changed.
    pub fn endpoints(&self) -> Vec<PathEndpoint<'_>> {
        match self.status {
            ChangeStatus::Renamed => {
                let mut out = Vec::with_capacity(2);
                if let Some(previous) = &self.previous_path {
                    out.push(PathEndpoint {
                        path: previous,
                        role: EndpointRole::RenamedFrom,
                    });
                }
                out.push(PathEndpoint {
                    path: &self.path,
                    role: EndpointRole::RenamedTo,
                });
                out
            }
            ChangeStatus::Copied => vec![PathEndpoint {
                path: &self.path,
                role: EndpointRole::CopiedTo,
            }],
            ChangeStatus::Added => vec![PathEndpoint {
                path: &self.path,
                role: EndpointRole::Added,
            }],
            ChangeStatus::Deleted => vec![PathEndpoint {
                path: &self.path,
                role: EndpointRole::Deleted,
            }],
            ChangeStatus::Modified => vec![PathEndpoint {
                path: &self.path,
                role: EndpointRole::Modified,
            }],
            ChangeStatus::TypeChanged => vec![PathEndpoint {
                path: &self.path,
                role: EndpointRole::TypeChanged,
            }],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeSet {
    pub base_sha: String,
    pub head_sha: String,
    pub files: Vec<ChangedFile>,
    /// Sum of known added lines. Binary files contribute nothing here and
    /// are listed in `binary_files` instead.
    pub added_lines: u64,
    /// Sum of known deleted lines.
    pub deleted_lines: u64,
    pub binary_files: Vec<String>,
}

impl ChangeSet {
    pub fn changed_files(&self) -> usize {
        self.files.len()
    }

    /// Whether every changed file has known line counts.
    pub fn line_counts_complete(&self) -> bool {
        self.binary_files.is_empty()
    }
}

/// A discovered Git work tree.
#[derive(Debug, Clone)]
pub struct GitRepository {
    root: PathBuf,
}

impl GitRepository {
    /// Discover the work tree containing `path`.
    pub fn discover(path: impl AsRef<Path>) -> Result<Self, GitError> {
        let path = path.as_ref();
        let output = Command::new("git")
            .arg("-C")
            .arg(path)
            .args(["rev-parse", "--show-toplevel"])
            .env("GIT_OPTIONAL_LOCKS", "0")
            .output()
            .map_err(|err| GitError::RepositoryNotFound {
                path: path.to_path_buf(),
                message: err.to_string(),
            })?;
        if !output.status.success() {
            return Err(GitError::RepositoryNotFound {
                path: path.to_path_buf(),
                message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }
        let root = String::from_utf8(output.stdout)
            .map_err(|_| GitError::NonUtf8("repository root path".to_string()))?;
        let root = root.trim_end_matches(['\r', '\n']);
        if root.is_empty() {
            return Err(GitError::RepositoryNotFound {
                path: path.to_path_buf(),
                message: "empty repository root".to_string(),
            });
        }
        Ok(Self {
            root: PathBuf::from(root),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn run(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_PAGER", "cat")
            .output()
            .map_err(|err| GitError::CommandFailed {
                command: format!("git {}", args.join(" ")),
                message: err.to_string(),
            })?;
        if !output.status.success() {
            return Err(GitError::CommandFailed {
                command: format!("git {}", args.join(" ")),
                message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }
        Ok(output.stdout)
    }

    /// Resolve a revision to a full commit id.
    ///
    /// The revision is passed after `--end-of-options`, and revisions that
    /// start with `-` are rejected, so a rev can never be interpreted as a
    /// Git option.
    pub fn resolve_commit(&self, rev: &str) -> Result<String, GitError> {
        validate_rev(rev)?;
        let spec = format!("{rev}^{{commit}}");
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args([
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &spec,
            ])
            .env("GIT_OPTIONAL_LOCKS", "0")
            .output()
            .map_err(|err| GitError::CommitNotFound {
                rev: rev.to_string(),
                message: err.to_string(),
            })?;
        if !output.status.success() {
            return Err(GitError::CommitNotFound {
                rev: rev.to_string(),
                message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }
        let sha = String::from_utf8(output.stdout)
            .map_err(|_| GitError::NonUtf8("resolved commit id".to_string()))?;
        let sha = sha.trim();
        if sha.is_empty()
            || !sha
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(GitError::CommitNotFound {
                rev: rev.to_string(),
                message: format!("unexpected rev-parse output: {sha:?}"),
            });
        }
        Ok(sha.to_string())
    }

    /// Whether `ancestor` is an ancestor of (or equal to) `descendant`.
    ///
    /// Read-only: uses `git merge-base --is-ancestor`. Both revisions are
    /// resolved to full commit ids first, so they can never be interpreted as
    /// options.
    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool, GitError> {
        let ancestor = self.resolve_commit(ancestor)?;
        let descendant = self.resolve_commit(descendant)?;
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(["merge-base", "--is-ancestor", &ancestor, &descendant])
            .env("GIT_OPTIONAL_LOCKS", "0")
            .output()
            .map_err(|err| GitError::CommandFailed {
                command: "git merge-base --is-ancestor".to_string(),
                message: err.to_string(),
            })?;
        match output.status.code() {
            Some(0) => Ok(true),
            // merge-base --is-ancestor exits 1 for "not an ancestor", which
            // also covers unrelated commits.
            Some(1) => Ok(false),
            _ => Err(GitError::CommandFailed {
                command: "git merge-base --is-ancestor".to_string(),
                message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            }),
        }
    }

    /// Diff two commits (both resolved to full ids) without touching the
    /// working tree.
    pub fn diff(&self, base: &str, head: &str) -> Result<ChangeSet, GitError> {
        let base_sha = self.resolve_commit(base)?;
        let head_sha = self.resolve_commit(head)?;
        let name_status = self.run(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--find-renames",
            "--name-status",
            "-z",
            &base_sha,
            &head_sha,
            "--",
        ])?;
        let numstat = self.run(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--find-renames",
            "--numstat",
            "-z",
            &base_sha,
            &head_sha,
            "--",
        ])?;
        let names = parse_name_status(&name_status)?;
        let stats = parse_numstat(&numstat)?;
        if names.len() != stats.len() {
            return Err(GitError::MalformedDiff(format!(
                "name-status reported {} entries but numstat reported {}",
                names.len(),
                stats.len()
            )));
        }
        let mut files = Vec::with_capacity(names.len());
        let mut added_lines = 0u64;
        let mut deleted_lines = 0u64;
        let mut binary_files = Vec::new();
        for (name, stat) in names.into_iter().zip(stats) {
            match name.status {
                ChangeStatus::Renamed | ChangeStatus::Copied => {
                    if name.path != stat.path || name.previous_path != stat.previous_path {
                        return Err(GitError::MalformedDiff(format!(
                            "rename/copy path mismatch between name-status and numstat for {:?}",
                            name.path
                        )));
                    }
                }
                _ => {
                    if name.path != stat.path || stat.previous_path.is_some() {
                        return Err(GitError::MalformedDiff(format!(
                            "path mismatch between name-status and numstat for {:?}",
                            name.path
                        )));
                    }
                }
            }
            match (stat.added_lines, stat.deleted_lines) {
                (Some(added), Some(deleted)) => {
                    added_lines = added_lines.checked_add(added).ok_or_else(|| {
                        GitError::MalformedDiff("added line count overflow".to_string())
                    })?;
                    deleted_lines = deleted_lines.checked_add(deleted).ok_or_else(|| {
                        GitError::MalformedDiff("deleted line count overflow".to_string())
                    })?;
                }
                (None, None) => binary_files.push(name.path.clone()),
                _ => {
                    return Err(GitError::MalformedDiff(format!(
                        "partially binary numstat for {:?}",
                        name.path
                    )))
                }
            }
            files.push(ChangedFile {
                status: name.status,
                path: name.path,
                previous_path: name.previous_path,
                added_lines: stat.added_lines,
                deleted_lines: stat.deleted_lines,
            });
        }
        Ok(ChangeSet {
            base_sha,
            head_sha,
            files,
            added_lines,
            deleted_lines,
            binary_files,
        })
    }
}

fn validate_rev(rev: &str) -> Result<(), GitError> {
    if rev.is_empty() || rev.len() > 256 {
        return Err(GitError::CommitNotFound {
            rev: rev.to_string(),
            message: "revision must be 1..=256 bytes".to_string(),
        });
    }
    if rev.starts_with('-') {
        return Err(GitError::CommitNotFound {
            rev: rev.to_string(),
            message: "revision must not start with '-'".to_string(),
        });
    }
    if rev.chars().any(|c| c.is_control() || c == '\0') {
        return Err(GitError::CommitNotFound {
            rev: rev.to_string(),
            message: "revision must not contain control characters".to_string(),
        });
    }
    Ok(())
}

#[derive(Debug)]
struct NameStatusEntry {
    status: ChangeStatus,
    path: String,
    previous_path: Option<String>,
}

#[derive(Debug)]
struct NumStatEntry {
    path: String,
    previous_path: Option<String>,
    added_lines: Option<u64>,
    deleted_lines: Option<u64>,
}

fn utf8(bytes: &[u8], what: &str) -> Result<String, GitError> {
    let value = std::str::from_utf8(bytes)
        .map_err(|_| GitError::NonUtf8(format!("{what} is not valid UTF-8")))?;
    if value.is_empty() {
        return Err(GitError::MalformedDiff(format!("empty {what}")));
    }
    Ok(value.to_string())
}

fn split_z(bytes: &[u8]) -> Vec<&[u8]> {
    let mut parts: Vec<&[u8]> = bytes.split(|b| *b == 0).collect();
    // The stream ends with NUL, which yields one trailing empty part.
    if parts.last().is_some_and(|part| part.is_empty()) {
        parts.pop();
    }
    parts
}

fn parse_name_status(bytes: &[u8]) -> Result<Vec<NameStatusEntry>, GitError> {
    let tokens = split_z(bytes);
    let mut entries = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        let status_text =
            std::str::from_utf8(token).map_err(|_| GitError::NonUtf8("diff status".to_string()))?;
        let first = status_text
            .chars()
            .next()
            .ok_or_else(|| GitError::MalformedDiff("empty diff status".to_string()))?;
        match first {
            'R' | 'C' => {
                let old = tokens.get(index + 1).ok_or_else(|| {
                    GitError::MalformedDiff("rename/copy without source path".to_string())
                })?;
                let new = tokens.get(index + 2).ok_or_else(|| {
                    GitError::MalformedDiff("rename/copy without destination path".to_string())
                })?;
                entries.push(NameStatusEntry {
                    status: if first == 'R' {
                        ChangeStatus::Renamed
                    } else {
                        ChangeStatus::Copied
                    },
                    path: utf8(new, "rename/copy destination")?,
                    previous_path: Some(utf8(old, "rename/copy source")?),
                });
                index += 3;
            }
            'A' | 'M' | 'D' | 'T' => {
                if status_text.len() != 1 {
                    return Err(GitError::MalformedDiff(format!(
                        "unexpected status token {status_text:?}"
                    )));
                }
                let path = tokens.get(index + 1).ok_or_else(|| {
                    GitError::MalformedDiff(format!("status {status_text} without path"))
                })?;
                let status = match first {
                    'A' => ChangeStatus::Added,
                    'M' => ChangeStatus::Modified,
                    'D' => ChangeStatus::Deleted,
                    'T' => ChangeStatus::TypeChanged,
                    _ => unreachable!(),
                };
                entries.push(NameStatusEntry {
                    status,
                    path: utf8(path, "changed path")?,
                    previous_path: None,
                });
                index += 2;
            }
            'U' => {
                return Err(GitError::MalformedDiff(
                    "unmerged path (U) is not supported".to_string(),
                ))
            }
            'X' => {
                return Err(GitError::MalformedDiff(
                    "unknown change type (X) is not supported".to_string(),
                ))
            }
            'B' => {
                return Err(GitError::MalformedDiff(
                    "broken pairing (B) is not supported".to_string(),
                ))
            }
            other => {
                return Err(GitError::MalformedDiff(format!(
                    "unexpected status token {other:?}"
                )))
            }
        }
    }
    Ok(entries)
}

fn parse_count(bytes: &[u8]) -> Result<Option<u64>, GitError> {
    if bytes == b"-" {
        return Ok(None);
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| GitError::NonUtf8("line count".to_string()))?;
    text.parse::<u64>()
        .map(Some)
        .map_err(|_| GitError::MalformedDiff(format!("invalid line count {text:?}")))
}

fn parse_numstat(bytes: &[u8]) -> Result<Vec<NumStatEntry>, GitError> {
    let tokens = split_z(bytes);
    let mut entries = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        let mut fields = token.splitn(3, |b| *b == b'\t');
        let added = fields
            .next()
            .ok_or_else(|| GitError::MalformedDiff("numstat without added count".to_string()))?;
        let deleted = fields
            .next()
            .ok_or_else(|| GitError::MalformedDiff("numstat without deleted count".to_string()))?;
        let path = fields
            .next()
            .ok_or_else(|| GitError::MalformedDiff("numstat without path".to_string()))?;
        let added_lines = parse_count(added)?;
        let deleted_lines = parse_count(deleted)?;
        if matches!(
            (added_lines, deleted_lines),
            (Some(_), None) | (None, Some(_))
        ) {
            return Err(GitError::MalformedDiff(
                "numstat has a partially binary line count".to_string(),
            ));
        }
        if path.is_empty() {
            // Rename/copy: the record's path field is empty and the two
            // paths follow as separate NUL-delimited tokens.
            let old = tokens.get(index + 1).ok_or_else(|| {
                GitError::MalformedDiff("numstat rename without source path".to_string())
            })?;
            let new = tokens.get(index + 2).ok_or_else(|| {
                GitError::MalformedDiff("numstat rename without destination path".to_string())
            })?;
            entries.push(NumStatEntry {
                path: utf8(new, "numstat rename destination")?,
                previous_path: Some(utf8(old, "numstat rename source")?),
                added_lines,
                deleted_lines,
            });
            index += 3;
        } else {
            entries.push(NumStatEntry {
                path: utf8(path, "numstat path")?,
                previous_path: None,
                added_lines,
                deleted_lines,
            });
            index += 1;
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_name_status_is_rejected() {
        for input in [
            b"R100\0only-old\0".as_slice(),
            b"U\0path\0",
            b"X\0path\0",
            b"B\0path\0",
            b"Z\0path\0",
            b"A\0",
        ] {
            assert!(
                matches!(parse_name_status(input), Err(GitError::MalformedDiff(_))),
                "{input:?}"
            );
        }
    }

    #[test]
    fn non_utf8_paths_are_rejected() {
        assert!(matches!(
            parse_name_status(b"A\0\xff\0"),
            Err(GitError::NonUtf8(_))
        ));
        assert!(matches!(
            parse_numstat(b"1\t0\t\xff\0"),
            Err(GitError::NonUtf8(_))
        ));
    }

    #[test]
    fn malformed_numstat_is_rejected() {
        for input in [
            b"1\t2\t\0old\0".as_slice(), // rename without destination
            b"-\t2\tpath\0",             // partially binary
            b"x\t2\tpath\0",             // non-numeric
            b"1\t\0",                    // missing fields
        ] {
            assert!(
                matches!(parse_numstat(input), Err(GitError::MalformedDiff(_))),
                "{input:?}"
            );
        }
    }

    #[test]
    fn valid_rename_numstat_is_parsed() {
        let entries = parse_numstat(b"3\t1\t\0old name.txt\0new name.txt\0").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "new name.txt");
        assert_eq!(entries[0].previous_path.as_deref(), Some("old name.txt"));
        assert_eq!(entries[0].added_lines, Some(3));
        assert_eq!(entries[0].deleted_lines, Some(1));
    }
}
