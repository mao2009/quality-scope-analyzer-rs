//! Approval records.
//!
//! An approval record is only a consistency statement: "this HEAD was
//! approved under this contract digest". The CLI cannot authenticate the
//! approver. Treating a candidate-generated record as authorization is a
//! trust-boundary mistake; see `docs/trust-boundary.md`.

use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use quality_scope_contract::digest::is_sha256_digest;

use crate::evidence::is_full_commit_sha;

pub const APPROVAL_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum ApprovalError {
    #[error("failed to read approval {path}: {source}")]
    Io {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("approval JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported approval schema_version {found}; this build supports {supported}")]
    UnsupportedSchema { found: u32, supported: u32 },
    #[error("invalid approval: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub schema_version: u32,
    /// HEAD this approval applies to. It is never inherited by a later HEAD.
    pub head_sha: String,
    /// Contract digest this approval applies to.
    pub contract_digest: String,
    pub approved_by: String,
    #[serde(default)]
    pub approved_at: Option<String>,
    /// Whether an external system authenticated the approver. The CLI only
    /// records this flag; it cannot verify it.
    #[serde(default)]
    pub authenticated: bool,
}

impl Approval {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ApprovalError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|source| ApprovalError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, ApprovalError> {
        let approval: Approval = serde_json::from_str(text)?;
        approval.validate()?;
        Ok(approval)
    }

    pub fn validate(&self) -> Result<(), ApprovalError> {
        if self.schema_version != APPROVAL_SCHEMA_VERSION {
            return Err(ApprovalError::UnsupportedSchema {
                found: self.schema_version,
                supported: APPROVAL_SCHEMA_VERSION,
            });
        }
        if !is_full_commit_sha(&self.head_sha) {
            return Err(ApprovalError::Invalid(format!(
                "head_sha must be a full lowercase commit id, got {:?}",
                self.head_sha
            )));
        }
        if !is_sha256_digest(&self.contract_digest) {
            return Err(ApprovalError::Invalid(format!(
                "contract_digest must look like sha256:<64 lowercase hex>, got {:?}",
                self.contract_digest
            )));
        }
        if self.approved_by.trim().is_empty() {
            return Err(ApprovalError::Invalid(
                "approved_by must not be empty".to_string(),
            ));
        }
        Ok(())
    }
}
