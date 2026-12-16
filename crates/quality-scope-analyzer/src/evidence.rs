//! Machine-readable check evidence.
//!
//! Evidence is deliberately minimal: it pins the exact candidate HEAD and
//! contract digest, and records check ids with an explicit status. It carries
//! no self-declared "approved" flag. The analyzer cannot authenticate who
//! produced evidence; that is an external trust decision (see
//! `docs/trust-boundary.md`).

use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use quality_scope_contract::digest::is_sha256_digest;

pub const EVIDENCE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum EvidenceError {
    #[error("failed to read evidence {path}: {source}")]
    Io {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("evidence JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported evidence schema_version {found}; this build supports {supported}")]
    UnsupportedSchema { found: u32, supported: u32 },
    #[error("invalid evidence: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    /// The check ran and succeeded.
    Pass,
    /// The check ran and reported a failure.
    Fail,
    /// The check could not run or errored.
    Error,
    /// The check was intentionally not run. Never treated as pass.
    Skipped,
}

impl CheckStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Error => "error",
            Self::Skipped => "skipped",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CheckEvidence {
    pub id: String,
    pub status: CheckStatus,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub details: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub schema_version: u32,
    /// Full commit id the checks ran against.
    pub head_sha: String,
    /// Digest of the exact contract bytes the checks were run under.
    pub contract_digest: String,
    #[serde(default)]
    pub checks: Vec<CheckEvidence>,
}

impl Evidence {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, EvidenceError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|source| EvidenceError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, EvidenceError> {
        let evidence: Evidence = serde_json::from_str(text)?;
        evidence.validate()?;
        Ok(evidence)
    }

    pub fn validate(&self) -> Result<(), EvidenceError> {
        if self.schema_version != EVIDENCE_SCHEMA_VERSION {
            return Err(EvidenceError::UnsupportedSchema {
                found: self.schema_version,
                supported: EVIDENCE_SCHEMA_VERSION,
            });
        }
        if !is_full_commit_sha(&self.head_sha) {
            return Err(EvidenceError::Invalid(format!(
                "head_sha must be a full lowercase commit id, got {:?}",
                self.head_sha
            )));
        }
        if !is_sha256_digest(&self.contract_digest) {
            return Err(EvidenceError::Invalid(format!(
                "contract_digest must look like sha256:<64 lowercase hex>, got {:?}",
                self.contract_digest
            )));
        }
        let mut seen = std::collections::BTreeSet::new();
        for check in &self.checks {
            if check.id.trim().is_empty() {
                return Err(EvidenceError::Invalid(
                    "check evidence id must not be empty".to_string(),
                ));
            }
            if check.id != check.id.trim() {
                return Err(EvidenceError::Invalid(format!(
                    "check evidence id {:?} has surrounding whitespace",
                    check.id
                )));
            }
            if !seen.insert(check.id.as_str()) {
                return Err(EvidenceError::Invalid(format!(
                    "duplicate check evidence id {:?}",
                    check.id
                )));
            }
        }
        Ok(())
    }

    pub fn check(&self, id: &str) -> Option<&CheckEvidence> {
        self.checks.iter().find(|check| check.id == id)
    }

    /// Sorted check ids, for deterministic summaries.
    pub fn sorted_check_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.checks.iter().map(|c| c.id.clone()).collect();
        ids.sort();
        ids
    }
}

/// Full Git object id: 40 hex (SHA-1) or 64 hex (SHA-256), lowercase.
pub fn is_full_commit_sha(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
