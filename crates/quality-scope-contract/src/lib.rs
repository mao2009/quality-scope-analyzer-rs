//! Versioned development contract for `quality-scope`.
//!
//! The contract is a TOML document that declares the development scope,
//! change budget, required checks, convergence policy and approval policy.
//! It is the single source of truth the analyzer compares against observed
//! Git changes and machine-readable evidence.
//!
//! Parsing is fail-closed: unknown fields, unsupported schema versions,
//! invalid values and contradictory settings are errors, never defaults.

pub mod compare;
pub mod digest;
pub mod error;
pub mod model;
pub mod paths;

pub use compare::{find_weakenings, Weakening};
pub use error::ContractError;
pub use model::{
    ApprovalPolicy, ChangePolicy, ChecksPolicy, Contract, ConvergencePolicy, FollowUpPolicy,
    FreezePolicy, Issue, CONTRACT_SCHEMA_VERSION,
};

use std::path::{Path, PathBuf};

/// A contract together with the digest of the exact bytes it was loaded from.
///
/// The digest is what evidence and approval records pin. It covers the raw
/// file bytes (including formatting), so any edit to the contract changes it.
#[derive(Debug, Clone)]
pub struct LoadedContract {
    pub contract: Contract,
    pub digest: String,
    pub path: PathBuf,
}

impl Contract {
    /// Load, validate and digest a contract file.
    pub fn load(path: impl AsRef<Path>) -> Result<LoadedContract, ContractError> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|source| ContractError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let text = std::str::from_utf8(&bytes).map_err(|_| ContractError::InvalidEncoding {
            path: path.to_path_buf(),
        })?;
        let contract = Self::parse(text)?;
        Ok(LoadedContract {
            contract,
            digest: digest::sha256_digest(&bytes),
            path: path.to_path_buf(),
        })
    }

    /// Parse and validate a contract from TOML text.
    pub fn parse(text: &str) -> Result<Contract, ContractError> {
        let contract: Contract = toml::from_str(text)?;
        if contract.schema_version != CONTRACT_SCHEMA_VERSION {
            return Err(ContractError::UnsupportedSchema {
                found: contract.schema_version,
                supported: CONTRACT_SCHEMA_VERSION,
            });
        }
        contract.validate()?;
        Ok(contract)
    }

    /// Validate semantic constraints that serde alone cannot express.
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.schema_version != CONTRACT_SCHEMA_VERSION {
            return Err(ContractError::UnsupportedSchema {
                found: self.schema_version,
                supported: CONTRACT_SCHEMA_VERSION,
            });
        }
        if self.issue.id.trim().is_empty() {
            return Err(ContractError::Invalid(
                "issue.id must not be empty".to_string(),
            ));
        }
        if self.change.allowed_paths.is_empty() {
            return Err(ContractError::Invalid(
                "change.allowed_paths must declare at least one allowed path".to_string(),
            ));
        }
        for pattern in self
            .change
            .allowed_paths
            .iter()
            .chain(self.change.forbidden_paths.iter())
            .chain(self.change.dependency_manifests.iter())
            .chain(self.freeze.allowed_paths.iter())
            .chain(self.freeze.forbidden_paths.iter())
        {
            paths::validate_pattern(pattern).map_err(|reason| {
                ContractError::Invalid(format!("invalid path pattern {pattern:?}: {reason}"))
            })?;
        }
        if self.change.dependency_manifests.is_empty() {
            return Err(ContractError::Invalid(
                "change.dependency_manifests must not be empty".to_string(),
            ));
        }
        for target in &self.follow_ups.allowed_targets {
            if target.trim().is_empty() {
                return Err(ContractError::Invalid(
                    "follow_ups.allowed_targets contains an empty target".to_string(),
                ));
            }
        }
        if self.checks.required.is_empty() {
            return Err(ContractError::Invalid(
                "checks.required must declare at least one required check".to_string(),
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for id in &self.checks.required {
            if id.trim().is_empty() {
                return Err(ContractError::Invalid(
                    "checks.required contains an empty check id".to_string(),
                ));
            }
            if id != id.trim() {
                return Err(ContractError::Invalid(format!(
                    "check id {id:?} has leading or trailing whitespace"
                )));
            }
            if !seen.insert(id.as_str()) {
                return Err(ContractError::Invalid(format!(
                    "duplicate required check id {id:?}"
                )));
            }
        }
        Ok(())
    }
}
