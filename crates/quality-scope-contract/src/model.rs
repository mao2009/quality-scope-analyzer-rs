//! Contract data model.
//!
//! Every struct denies unknown fields. A typo such as `allowed_path` instead
//! of `allowed_paths` is a load error, not a silently ignored setting.

use serde::{Deserialize, Serialize};

/// The only contract schema version this build understands.
pub const CONTRACT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    pub schema_version: u32,
    pub issue: Issue,
    pub change: ChangePolicy,
    pub checks: ChecksPolicy,
    #[serde(default)]
    pub convergence: ConvergencePolicy,
    #[serde(default)]
    pub approval: ApprovalPolicy,
    #[serde(default)]
    pub freeze: FreezePolicy,
    #[serde(default)]
    pub follow_ups: FollowUpPolicy,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Issue {
    /// Issue identifier, for example `"1"` or `"owner/repo#1"`.
    pub id: String,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChangePolicy {
    /// Repository-relative glob patterns that may change. `*` does not cross
    /// `/`; use `**` for a directory tree.
    pub allowed_paths: Vec<String>,
    /// Repository-relative glob patterns that may not change. Forbidden
    /// paths always win over allowed paths.
    #[serde(default)]
    pub forbidden_paths: Vec<String>,
    /// Whether dependency manifests may change without an approval.
    #[serde(default)]
    pub allow_dependency_manifest_changes: bool,
    /// Files treated as dependency manifests. Defaults to a conservative
    /// list of common lockfiles and manifests.
    #[serde(default = "default_dependency_manifests")]
    pub dependency_manifests: Vec<String>,
    pub max_changed_files: u64,
    pub max_added_lines: u64,
    pub max_deleted_lines: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChecksPolicy {
    /// Identifiers of checks that must have passing evidence before
    /// convergence. Matching is exact and case-sensitive.
    pub required: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ConvergencePolicy {
    /// Require an approval record for the exact HEAD and contract digest
    /// before declaring convergence eligible.
    #[serde(default)]
    pub require_approval: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ApprovalPolicy {
    /// Require an approval record even when no budget or manifest exception
    /// applies.
    #[serde(default)]
    pub required: bool,
}

/// Release-freeze policy.
///
/// While a freeze is active, only `allowed_paths` may change; every other
/// changed path is a freeze escape. `forbidden_paths` always wins over
/// `allowed_paths`. The policy is only consulted by `check`/`converge` when
/// the freeze is enabled (or `--freeze-since` is supplied).
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FreezePolicy {
    #[serde(default)]
    pub enabled: bool,
    /// Revision the freeze started at. When absent, the whole `base..head`
    /// change is treated as post-freeze.
    #[serde(default)]
    pub since: Option<String>,
    /// Path exceptions permitted during the freeze. An empty list means no
    /// change is permitted.
    #[serde(default)]
    pub allowed_paths: Vec<String>,
    /// Paths that may never change during the freeze, even if allowed.
    #[serde(default)]
    pub forbidden_paths: Vec<String>,
}

/// Follow-up transfer policy.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FollowUpPolicy {
    /// Issue targets that a follow-up may reference. Empty means any
    /// non-empty target is accepted (format is still validated).
    #[serde(default)]
    pub allowed_targets: Vec<String>,
}

/// Conservative default manifest list.
///
/// Every entry is prefixed with `**/` so manifests at any depth are detected,
/// including in Cargo/npm monorepos; `**/Cargo.toml` also matches the
/// repository-root `Cargo.toml`. It is deliberately only about file identity:
/// the analyzer does not claim to understand dependency semantics.
pub fn default_dependency_manifests() -> Vec<String> {
    [
        "Cargo.toml",
        "Cargo.lock",
        "package.json",
        "package-lock.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "pyproject.toml",
        "poetry.lock",
        "requirements.txt",
        "uv.lock",
        "Pipfile",
        "Pipfile.lock",
        "go.mod",
        "go.sum",
        "Gemfile",
        "Gemfile.lock",
        "pom.xml",
        "build.gradle",
        "build.gradle.kts",
        "gradle.lockfile",
        "composer.json",
        "composer.lock",
    ]
    .iter()
    .map(|name| format!("**/{name}"))
    .collect()
}
