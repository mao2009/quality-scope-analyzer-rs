//! Convergence rounds, finding identity, follow-up transfer, residual risk,
//! release freeze and post-review HEAD checks.
//!
//! Everything here is deterministic set arithmetic over explicitly declared
//! fields. Severity is never inferred: it comes from the diagnostic that the
//! analyzer already produced. The module does not decide that a finding is
//! "minor"; it only classifies the explicit severity and the explicit
//! disposition records.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use quality_scope_adapter_git::ChangeSet;
use quality_scope_contract::{
    digest::{is_sha256_digest, sha256_digest},
    paths, Contract,
};

use crate::diagnostic::{Diagnostic, Severity, State};
use crate::evidence::is_full_commit_sha;
use crate::report::Report;
use crate::rules;

/// Schema version of a previous machine-readable report that this build can
/// read. Reports are accepted at the same version as the current output.
pub const PREVIOUS_REPORT_SCHEMA_VERSION: u32 = 1;
/// Schema version of a convergence record (follow-ups and residual risks).
pub const CONVERGENCE_RECORD_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum ConvergenceError {
    #[error("failed to read {kind} {path}: {source}")]
    Io {
        kind: &'static str,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{kind} JSON is invalid: {source}")]
    Json {
        kind: &'static str,
        #[source]
        source: serde_json::Error,
    },
    #[error("unsupported {kind} schema_version {found}; this build supports {supported}")]
    UnsupportedSchema {
        kind: &'static str,
        found: u32,
        supported: u32,
    },
    #[error("invalid {kind}: {message}")]
    Invalid { kind: &'static str, message: String },
}

/// One finding, identified by stable fields only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Deterministic identity derived from `rule_id`, `target` and `evidence`.
    pub id: String,
    pub rule_id: String,
    /// Path, or the empty string for a repository-wide finding.
    #[serde(default)]
    pub target: String,
    /// Check ids or contract fields the finding is about.
    #[serde(default)]
    pub evidence: Vec<String>,
    pub severity: Severity,
    pub state: State,
}

impl Finding {
    pub fn from_diagnostic(diagnostic: &Diagnostic) -> Self {
        let target = diagnostic.path.clone().unwrap_or_default();
        let evidence: Vec<String> = diagnostic.subject.iter().cloned().collect();
        Self {
            id: finding_id(&diagnostic.rule_id, &target, &evidence),
            rule_id: diagnostic.rule_id.clone(),
            target,
            evidence,
            severity: diagnostic.severity,
            state: diagnostic.state,
        }
    }
}

/// Stable finding identity.
///
/// It is a SHA-256 over the rule id, the target and the sorted evidence/check
/// ids. Free-form prose (messages, reasons, actions) is deliberately excluded,
/// so rewording a message never creates a new finding.
pub fn finding_id(rule_id: &str, target: &str, evidence: &[String]) -> String {
    let mut input = Vec::new();
    input.extend_from_slice(b"quality-scope-finding-v1\0");
    input.extend_from_slice(rule_id.as_bytes());
    input.push(0);
    input.extend_from_slice(target.as_bytes());
    input.push(0);
    let mut evidence = evidence.to_vec();
    evidence.sort();
    evidence.dedup();
    for item in evidence {
        input.extend_from_slice(item.as_bytes());
        input.push(0);
    }
    // sha256_digest returns "sha256:<64 hex>"; keep the first 128 bits.
    let digest = sha256_digest(&input);
    let hex = digest.strip_prefix("sha256:").expect("digest prefix");
    format!("qsf-{}", &hex[..32])
}

/// Unique findings for one report, in deterministic identity order.
pub fn findings_from_diagnostics(diagnostics: &[Diagnostic]) -> Vec<Finding> {
    let mut unique: BTreeMap<String, Finding> = BTreeMap::new();
    for diagnostic in diagnostics {
        let finding = Finding::from_diagnostic(diagnostic);
        unique.entry(finding.id.clone()).or_insert(finding);
    }
    unique.into_values().collect()
}

/// A previous machine-readable report.
///
/// Only the version, diagnostics and optional findings are read. Unknown
/// fields are ignored on purpose so a newer report can still be a valid
/// history input. A report without `findings` (every v1 report) is mapped from
/// its diagnostics.
#[derive(Debug, Clone, Deserialize)]
pub struct PreviousReport {
    pub schema_version: u32,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
    #[serde(default)]
    pub findings: Option<Vec<Finding>>,
}

impl PreviousReport {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConvergenceError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|source| ConvergenceError::Io {
            kind: "previous report",
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, ConvergenceError> {
        let report: PreviousReport =
            serde_json::from_str(text).map_err(|source| ConvergenceError::Json {
                kind: "previous report",
                source,
            })?;
        report.validate()?;
        Ok(report)
    }

    pub fn validate(&self) -> Result<(), ConvergenceError> {
        if self.schema_version != PREVIOUS_REPORT_SCHEMA_VERSION {
            return Err(ConvergenceError::UnsupportedSchema {
                kind: "previous report",
                found: self.schema_version,
                supported: PREVIOUS_REPORT_SCHEMA_VERSION,
            });
        }
        if let Some(findings) = &self.findings {
            for finding in findings {
                let expected = finding_id(&finding.rule_id, &finding.target, &finding.evidence);
                if finding.id != expected {
                    return Err(ConvergenceError::Invalid {
                        kind: "previous report",
                        message: format!(
                            "finding id {:?} does not match its stable fields (expected {expected})",
                            finding.id
                        ),
                    });
                }
            }
        }
        Ok(())
    }

    /// Findings with stored ids re-verified against their stable fields.
    pub fn effective_findings(&self) -> Result<Vec<Finding>, ConvergenceError> {
        self.validate()?;
        match &self.findings {
            Some(findings) => Ok(findings.clone()),
            None => Ok(findings_from_diagnostics(&self.diagnostics)),
        }
    }
}

/// Explicit disposition of a finding. Anything else is rejected by serde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferDisposition {
    /// Moved to a follow-up issue.
    Transferred,
    /// Kept as accepted residual risk.
    Accepted,
}

/// One formal follow-up transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowUp {
    pub finding_id: String,
    pub disposition: TransferDisposition,
    pub owner: String,
    pub reason: String,
    pub target_issue: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub head_sha: String,
    pub contract_digest: String,
}

/// One owner-approved residual risk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResidualRisk {
    pub finding_id: String,
    pub approval_id: String,
    pub scope: String,
    pub approved_by: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub head_sha: String,
    pub contract_digest: String,
}

/// Versioned record carrying follow-up transfers and residual risks.
///
/// It is a consistency statement, not an authorization: like an approval it is
/// pinned to one HEAD and contract digest and is only as trustworthy as the
/// external system that produced it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConvergenceRecord {
    pub schema_version: u32,
    pub head_sha: String,
    pub contract_digest: String,
    #[serde(default)]
    pub follow_ups: Vec<FollowUp>,
    #[serde(default)]
    pub residual_risks: Vec<ResidualRisk>,
}

impl ConvergenceRecord {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConvergenceError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|source| ConvergenceError::Io {
            kind: "convergence record",
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, ConvergenceError> {
        let record: ConvergenceRecord =
            serde_json::from_str(text).map_err(|source| ConvergenceError::Json {
                kind: "convergence record",
                source,
            })?;
        record.validate()?;
        Ok(record)
    }

    pub fn validate(&self) -> Result<(), ConvergenceError> {
        if self.schema_version != CONVERGENCE_RECORD_SCHEMA_VERSION {
            return Err(ConvergenceError::UnsupportedSchema {
                kind: "convergence record",
                found: self.schema_version,
                supported: CONVERGENCE_RECORD_SCHEMA_VERSION,
            });
        }
        if !is_full_commit_sha(&self.head_sha) {
            return Err(ConvergenceError::Invalid {
                kind: "convergence record",
                message: format!(
                    "head_sha must be a full lowercase commit id, got {:?}",
                    self.head_sha
                ),
            });
        }
        if !is_sha256_digest(&self.contract_digest) {
            return Err(ConvergenceError::Invalid {
                kind: "convergence record",
                message: format!(
                    "contract_digest must look like sha256:<64 lowercase hex>, got {:?}",
                    self.contract_digest
                ),
            });
        }
        for follow_up in &self.follow_ups {
            require_non_empty("follow_up.finding_id", &follow_up.finding_id)?;
            require_non_empty("follow_up.owner", &follow_up.owner)?;
            require_non_empty("follow_up.reason", &follow_up.reason)?;
            require_non_empty("follow_up.target_issue", &follow_up.target_issue)?;
            if let Some(expires_at) = &follow_up.expires_at {
                require_non_empty("follow_up.expires_at", expires_at)?;
            }
            if !is_full_commit_sha(&follow_up.head_sha) {
                return Err(ConvergenceError::Invalid {
                    kind: "convergence record",
                    message: format!(
                        "follow_up {:?} head_sha must be a full lowercase commit id",
                        follow_up.finding_id
                    ),
                });
            }
            if !is_sha256_digest(&follow_up.contract_digest) {
                return Err(ConvergenceError::Invalid {
                    kind: "convergence record",
                    message: format!(
                        "follow_up {:?} contract_digest must look like sha256:<64 lowercase hex>",
                        follow_up.finding_id
                    ),
                });
            }
        }
        for risk in &self.residual_risks {
            require_non_empty("residual_risk.finding_id", &risk.finding_id)?;
            require_non_empty("residual_risk.approval_id", &risk.approval_id)?;
            require_non_empty("residual_risk.scope", &risk.scope)?;
            require_non_empty("residual_risk.approved_by", &risk.approved_by)?;
            require_non_empty("residual_risk.reason", &risk.reason)?;
            if let Some(expires_at) = &risk.expires_at {
                require_non_empty("residual_risk.expires_at", expires_at)?;
            }
            if !is_full_commit_sha(&risk.head_sha) {
                return Err(ConvergenceError::Invalid {
                    kind: "convergence record",
                    message: format!(
                        "residual_risk {:?} head_sha must be a full lowercase commit id",
                        risk.finding_id
                    ),
                });
            }
            if !is_sha256_digest(&risk.contract_digest) {
                return Err(ConvergenceError::Invalid {
                    kind: "convergence record",
                    message: format!(
                        "residual_risk {:?} contract_digest must look like sha256:<64 lowercase hex>",
                        risk.finding_id
                    ),
                });
            }
        }
        Ok(())
    }
}

fn require_non_empty(field: &str, value: &str) -> Result<(), ConvergenceError> {
    if value.trim().is_empty() {
        return Err(ConvergenceError::Invalid {
            kind: "convergence record",
            message: format!("{field} must not be empty"),
        });
    }
    Ok(())
}

/// Post-freeze change observation, resolved by the caller through the
/// read-only Git adapter.
pub struct FreezeInput<'a> {
    /// Revision the freeze started at, when one is known.
    pub since: Option<String>,
    /// Changes between the freeze start and the candidate HEAD.
    pub changes: &'a ChangeSet,
}

/// Optional inputs for a convergence report.
#[derive(Default)]
pub struct ConvergenceInputs<'a> {
    pub previous_reports: &'a [PreviousReport],
    pub record: Option<&'a ConvergenceRecord>,
    /// Full commit id of the final independent review, already resolved.
    pub final_review_head: Option<&'a str>,
    pub freeze: Option<FreezeInput<'a>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeClass {
    ProductCode,
    DocsOnly,
    TestsOnly,
}

impl ChangeClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ProductCode => "product_code",
            Self::DocsOnly => "docs_only",
            Self::TestsOnly => "tests_only",
        }
    }
}

/// Classify one changed path deterministically.
///
/// - docs: under `docs/`, or a Markdown/text document (`*.md`, `*.txt`,
///   `*.rst`, `*.adoc`), or a changelog/license/readme at any depth;
/// - tests: under `tests/`, `test/`, a `tests` path component, or a file named
///   `test_*` / `*_test.*` / `*.test.*` / `*_tests.*`;
/// - everything else is product code.
///
/// The classification only describes a path; it never decides whether a change
/// is acceptable.
pub fn classify_path(path: &str) -> ChangeClass {
    let lower = path.to_ascii_lowercase();
    let components: Vec<&str> = lower.split('/').collect();
    let file_name = components.last().copied().unwrap_or("");
    let is_doc = lower.starts_with("docs/")
        || components.contains(&"docs")
        || file_name.ends_with(".md")
        || file_name.ends_with(".txt")
        || file_name.ends_with(".rst")
        || file_name.ends_with(".adoc")
        || file_name.starts_with("readme")
        || file_name.starts_with("changelog")
        || file_name.starts_with("license");
    if is_doc {
        return ChangeClass::DocsOnly;
    }
    let is_test = components.contains(&"tests")
        || components.contains(&"test")
        || file_name.starts_with("test_")
        || file_name.contains("_test.")
        || file_name.contains(".test.")
        || file_name.contains("_tests.");
    if is_test {
        return ChangeClass::TestsOnly;
    }
    ChangeClass::ProductCode
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreezeEscape {
    pub path: String,
    pub class: ChangeClass,
    pub forbidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreezeSummary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    pub escapes: Vec<FreezeEscape>,
    pub docs_only: bool,
    pub tests_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalReviewSummary {
    pub head_sha: String,
    pub matches_head: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrendDirection {
    Improving,
    Stable,
    Worsening,
}

impl TrendDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Improving => "improving",
            Self::Stable => "stable",
            Self::Worsening => "worsening",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeverityTrend {
    pub error: i64,
    pub warning: i64,
    pub info: i64,
    pub direction: TrendDirection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConvergenceDecision {
    MergeReady,
    NotReady,
}

impl ConvergenceDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MergeReady => "MERGE_READY",
            Self::NotReady => "NOT_READY",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvergenceSummary {
    pub round: usize,
    pub previous_reports: usize,
    pub initial_findings: usize,
    pub resolved: usize,
    pub unresolved: usize,
    pub recurring: usize,
    pub duplicate: usize,
    pub new_findings: usize,
    pub follow_up_transfers: usize,
    pub residual_risks: usize,
    pub severity_trend: SeverityTrend,
    /// True when the only findings that changed since the previous round are
    /// non-blocking (info, or an explicitly dispositioned warning).
    pub minor_churn: bool,
    pub decision: ConvergenceDecision,
    pub blocking_findings: Vec<String>,
    pub unapproved_major: Vec<String>,
    pub accepted_residual_risks: Vec<String>,
    pub rejected_waivers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freeze: Option<FreezeSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_review: Option<FinalReviewSummary>,
}

/// Append convergence, follow-up, freeze and final-review evaluation to an
/// already computed report.
///
/// The report's severity is never downgraded and findings are never removed:
/// diagnostics and the `convergence` summary are only added.
pub fn attach_convergence(
    report: &mut Report,
    contract: &Contract,
    inputs: &ConvergenceInputs<'_>,
) {
    let current_head = report.head.resolved.clone().unwrap_or_default();
    let contract_digest = report.contract.digest.clone().unwrap_or_default();
    let mut diagnostics: Vec<Diagnostic> = Vec::new();

    // --- previous rounds -------------------------------------------------
    let mut rounds: Vec<BTreeMap<String, Finding>> = Vec::new();
    let mut round_raw_counts: Vec<usize> = Vec::new();
    for previous in inputs.previous_reports {
        match previous.effective_findings() {
            Ok(findings) => {
                let raw = if previous.findings.is_some() {
                    previous.findings.as_ref().map_or(0, Vec::len)
                } else {
                    previous.diagnostics.len()
                };
                round_raw_counts.push(raw);
                rounds.push(findings.into_iter().map(|f| (f.id.clone(), f)).collect());
            }
            Err(error) => diagnostics.push(Diagnostic::new(
                rules::CONVERGENCE_HISTORY_INVALID,
                Severity::Error,
                State::InvalidInput,
                None,
                format!("previous report could not be read: {error}"),
                "a convergence round history must be valid machine-readable input",
                "fix or drop the invalid previous report; never ignore it",
            )),
        }
    }

    let current_map: BTreeMap<String, Finding> = report
        .findings
        .iter()
        .cloned()
        .map(|f| (f.id.clone(), f))
        .collect();
    let mut previous_union: BTreeMap<String, Finding> = BTreeMap::new();
    for round in &rounds {
        for (id, finding) in round {
            previous_union
                .entry(id.clone())
                .or_insert_with(|| finding.clone());
        }
    }
    let last_round = rounds.last();

    let duplicate = round_raw_counts
        .iter()
        .zip(rounds.iter())
        .map(|(raw, round)| raw.saturating_sub(round.len()))
        .sum::<usize>()
        + report.diagnostics.len().saturating_sub(current_map.len());

    let resolved = previous_union
        .keys()
        .filter(|id| !current_map.contains_key(*id))
        .count();
    let recurring = current_map
        .keys()
        .filter(|id| previous_union.contains_key(*id))
        .count();
    let new_findings = if rounds.is_empty() {
        0
    } else {
        current_map
            .keys()
            .filter(|id| !previous_union.contains_key(*id))
            .count()
    };
    let initial_findings = match rounds.first() {
        Some(round) => round.len(),
        None => current_map.len(),
    };

    // --- follow-ups and residual risks -----------------------------------
    let mut dispositioned: BTreeSet<String> = BTreeSet::new();
    let mut accepted_residual_risks: Vec<String> = Vec::new();
    let mut rejected_waivers: Vec<String> = Vec::new();
    let mut follow_up_transfers = 0usize;
    let mut residual_risks = 0usize;
    let mut record_stale = false;

    if let Some(record) = inputs.record {
        if record.head_sha != current_head {
            record_stale = true;
            diagnostics.push(Diagnostic::new(
                rules::FOLLOWUP_STALE,
                Severity::Error,
                State::ApprovalStale,
                None,
                format!(
                    "convergence record targets HEAD {} but the candidate HEAD is {current_head}",
                    record.head_sha
                ),
                "a transfer or residual risk is never inherited by a later HEAD",
                "re-review the new HEAD and produce a new convergence record",
            ));
        }
        if record.contract_digest != contract_digest {
            record_stale = true;
            diagnostics.push(Diagnostic::new(
                rules::FOLLOWUP_STALE,
                Severity::Error,
                State::ApprovalStale,
                None,
                format!(
                    "convergence record targets contract {} but the candidate contract is {contract_digest}",
                    record.contract_digest
                ),
                "a transfer or residual risk is never inherited by a different contract",
                "re-review the contract change and produce a new convergence record",
            ));
        }

        let mut seen_follow_ups: BTreeSet<&str> = BTreeSet::new();
        for follow_up in &record.follow_ups {
            if !seen_follow_ups.insert(follow_up.finding_id.as_str()) {
                diagnostics.push(Diagnostic::new(
                    rules::FOLLOWUP_INVALID,
                    Severity::Error,
                    State::InvalidInput,
                    None,
                    format!("duplicate follow-up for finding {}", follow_up.finding_id),
                    "one finding has exactly one disposition",
                    "remove the duplicate follow-up record",
                ));
                continue;
            }
            let Some(finding) = current_map.get(&follow_up.finding_id) else {
                diagnostics.push(Diagnostic::new(
                    rules::FOLLOWUP_INVALID,
                    Severity::Error,
                    State::InvalidInput,
                    None,
                    format!(
                        "follow-up references unknown finding {}",
                        follow_up.finding_id
                    ),
                    "a transfer must reference the same finding id in this round",
                    "regenerate the finding id from this round's report",
                ));
                rejected_waivers.push(follow_up.finding_id.clone());
                continue;
            };
            if !entry_pin_matches(
                &follow_up.head_sha,
                &follow_up.contract_digest,
                &current_head,
                &contract_digest,
            ) {
                diagnostics.push(entry_pin_stale(
                    "follow-up",
                    &finding.id,
                    &follow_up.head_sha,
                    &follow_up.contract_digest,
                    &current_head,
                    &contract_digest,
                ));
                rejected_waivers.push(finding.id.clone());
                continue;
            }
            if finding.severity == Severity::Error {
                diagnostics.push(Diagnostic::new(
                    rules::FOLLOWUP_BLOCKING,
                    Severity::Error,
                    State::AcceptanceFailed,
                    None,
                    format!(
                        "follow-up cannot transfer a blocking finding {} ({})",
                        finding.id, finding.rule_id
                    ),
                    "an unresolved merge blocker is never transferred",
                    "fix the finding or keep it blocking",
                ));
                rejected_waivers.push(finding.id.clone());
                continue;
            }
            if !contract.follow_ups.allowed_targets.is_empty()
                && !contract
                    .follow_ups
                    .allowed_targets
                    .iter()
                    .any(|target| target == &follow_up.target_issue)
            {
                diagnostics.push(Diagnostic::new(
                    rules::FOLLOWUP_TARGET_UNAPPROVED,
                    Severity::Warning,
                    State::ApprovalRequired,
                    None,
                    format!(
                        "follow-up target {} is not listed in follow_ups.allowed_targets",
                        follow_up.target_issue
                    ),
                    "the target issue must exist in the contract configuration",
                    "add the target to the trusted contract or retarget the follow-up",
                ));
                rejected_waivers.push(finding.id.clone());
                continue;
            }
            if record_stale {
                rejected_waivers.push(finding.id.clone());
                continue;
            }
            dispositioned.insert(finding.id.clone());
            match follow_up.disposition {
                TransferDisposition::Transferred => follow_up_transfers += 1,
                // An `accepted` follow-up is accounted as residual risk: it is
                // kept visible and is not counted as a transfer.
                TransferDisposition::Accepted => {
                    accepted_residual_risks.push(finding.id.clone());
                    residual_risks += 1;
                }
            }
        }

        let mut seen_risks: BTreeSet<&str> = BTreeSet::new();
        for risk in &record.residual_risks {
            if !seen_risks.insert(risk.finding_id.as_str()) {
                diagnostics.push(Diagnostic::new(
                    rules::RESIDUAL_INVALID,
                    Severity::Error,
                    State::InvalidInput,
                    None,
                    format!("duplicate residual risk for finding {}", risk.finding_id),
                    "one finding has exactly one residual-risk record",
                    "remove the duplicate residual-risk record",
                ));
                continue;
            }
            let Some(finding) = current_map.get(&risk.finding_id) else {
                diagnostics.push(Diagnostic::new(
                    rules::RESIDUAL_INVALID,
                    Severity::Error,
                    State::InvalidInput,
                    None,
                    format!(
                        "residual risk references unknown finding {}",
                        risk.finding_id
                    ),
                    "a residual risk must reference the same finding id in this round",
                    "regenerate the finding id from this round's report",
                ));
                continue;
            };
            if !entry_pin_matches(
                &risk.head_sha,
                &risk.contract_digest,
                &current_head,
                &contract_digest,
            ) {
                diagnostics.push(entry_pin_stale(
                    "residual risk",
                    &finding.id,
                    &risk.head_sha,
                    &risk.contract_digest,
                    &current_head,
                    &contract_digest,
                ));
                rejected_waivers.push(finding.id.clone());
                continue;
            }
            if finding.severity == Severity::Error {
                // The risk is recorded as rejected, but it never resolves a
                // merge blocker.
                diagnostics.push(Diagnostic::new(
                    rules::RESIDUAL_BLOCKING,
                    Severity::Error,
                    State::AcceptanceFailed,
                    None,
                    format!(
                        "residual risk cannot resolve blocking finding {} ({})",
                        finding.id, finding.rule_id
                    ),
                    "owner-approved residual risk never downgrades a merge blocker",
                    "fix the finding; the residual risk is rejected and does not unblock",
                ));
                rejected_waivers.push(finding.id.clone());
                continue;
            }
            if record_stale {
                continue;
            }
            accepted_residual_risks.push(finding.id.clone());
            dispositioned.insert(finding.id.clone());
            residual_risks += 1;
        }
    }

    // An explicit transfer/residual-risk record resolves the APPROVAL_REQUIRED
    // summary state for that finding. Severity and the finding itself are kept:
    // nothing is downgraded or hidden.
    for diagnostic in &mut report.diagnostics {
        if diagnostic.state == State::ApprovalRequired {
            let finding = Finding::from_diagnostic(diagnostic);
            if dispositioned.contains(&finding.id) {
                diagnostic.state = State::ApprovalSatisfied;
            }
        }
    }

    // --- MINOR churn -----------------------------------------------------
    let minor_churn = match last_round {
        None => false,
        Some(previous) => {
            let mut changed: BTreeSet<String> = BTreeSet::new();
            for id in previous.keys() {
                if !current_map.contains_key(id) {
                    changed.insert(id.clone());
                }
            }
            for (id, finding) in &current_map {
                match previous.get(id) {
                    None => {
                        changed.insert(id.clone());
                    }
                    Some(old) if old.severity != finding.severity => {
                        changed.insert(id.clone());
                    }
                    Some(_) => {}
                }
            }
            !changed.is_empty()
                && changed.iter().all(|id| {
                    let finding = current_map.get(id).or_else(|| previous.get(id));
                    match finding {
                        Some(f) => match f.severity {
                            Severity::Info => true,
                            Severity::Warning => dispositioned.contains(id),
                            Severity::Error => false,
                        },
                        None => false,
                    }
                })
        }
    };

    // --- severity trend --------------------------------------------------
    let (prev_error, prev_warning, prev_info) = match last_round {
        Some(round) => severity_counts(round.values()),
        None => (0, 0, 0),
    };
    let (error, warning, info) = severity_counts(current_map.values());
    let error_delta = error as i64 - prev_error as i64;
    let warning_delta = warning as i64 - prev_warning as i64;
    let info_delta = info as i64 - prev_info as i64;
    let direction = if error_delta < 0 || (error_delta == 0 && warning_delta < 0) {
        TrendDirection::Improving
    } else if error_delta > 0 || (error_delta == 0 && warning_delta > 0) {
        TrendDirection::Worsening
    } else {
        TrendDirection::Stable
    };

    // --- freeze ----------------------------------------------------------
    let mut freeze_summary = None;
    if let Some(freeze) = &inputs.freeze {
        let mut escapes: Vec<FreezeEscape> = Vec::new();
        let mut classes: Vec<ChangeClass> = Vec::new();
        let mut seen: BTreeSet<(String, bool)> = BTreeSet::new();
        for file in &freeze.changes.files {
            for endpoint in file.endpoints() {
                let path = endpoint.path;
                let class = classify_path(path);
                classes.push(class);
                let forbidden = paths::matches_any(&contract.freeze.forbidden_paths, path);
                let allowed = paths::matches_any(&contract.freeze.allowed_paths, path);
                if (forbidden || !allowed) && seen.insert((path.to_string(), forbidden)) {
                    escapes.push(FreezeEscape {
                        path: path.to_string(),
                        class,
                        forbidden,
                    });
                }
            }
        }
        for escape in &escapes {
            let (rule, message, reason) = if escape.forbidden {
                (
                    rules::FREEZE_FORBIDDEN,
                    format!(
                        "forbidden path changed during the release freeze: {} ({})",
                        escape.path,
                        escape.class.as_str()
                    ),
                    "freeze.forbidden_paths always wins over freeze.allowed_paths",
                )
            } else {
                (
                    rules::FREEZE_ESCAPE,
                    format!(
                        "path changed outside the release-freeze scope: {} ({})",
                        escape.path,
                        escape.class.as_str()
                    ),
                    "during a freeze only freeze.allowed_paths may change",
                )
            };
            diagnostics.push(Diagnostic::new(
                rule,
                Severity::Error,
                State::ScopeViolation,
                Some(&escape.path),
                message,
                reason,
                "revert the change, or obtain an owner-approved freeze exception in the trusted contract",
            ));
        }
        freeze_summary = Some(FreezeSummary {
            since: freeze.since.clone(),
            docs_only: !classes.is_empty() && classes.iter().all(|c| *c == ChangeClass::DocsOnly),
            tests_only: !classes.is_empty() && classes.iter().all(|c| *c == ChangeClass::TestsOnly),
            escapes,
        });
    }

    // --- final review HEAD ----------------------------------------------
    let mut final_review = None;
    if let Some(review_head) = inputs.final_review_head {
        let matches = review_head == current_head;
        if !matches {
            diagnostics.push(Diagnostic::new(
                rules::REVIEW_HEAD_MISMATCH,
                Severity::Error,
                State::EvidenceStale,
                None,
                format!(
                    "final review was performed on {review_head} but the candidate HEAD is {current_head}"
                ),
                "a review is only valid for the exact HEAD it reviewed",
                "re-run the independent review on the current HEAD, or revert to the reviewed HEAD",
            ));
        }
        final_review = Some(FinalReviewSummary {
            head_sha: review_head.to_string(),
            matches_head: matches,
        });
    }

    // --- decision --------------------------------------------------------
    let mut ready = crate::report::summarize(report.command, &report.diagnostics).exit_code == 0;
    let blocking_findings: Vec<String> = current_map
        .values()
        .filter(|f| f.severity == Severity::Error)
        .map(|f| f.id.clone())
        .collect();
    if !blocking_findings.is_empty() {
        ready = false;
    }
    let unapproved_major: Vec<String> = current_map
        .values()
        .filter(|f| f.severity == Severity::Warning)
        .filter(|f| f.state != State::ApprovalSatisfied)
        .filter(|f| !dispositioned.contains(&f.id))
        .map(|f| f.id.clone())
        .collect();
    if !unapproved_major.is_empty() {
        ready = false;
    }
    if freeze_summary
        .as_ref()
        .is_some_and(|freeze| !freeze.escapes.is_empty())
    {
        ready = false;
    }
    if final_review
        .as_ref()
        .is_some_and(|review| !review.matches_head)
    {
        ready = false;
    }
    if !rejected_waivers.is_empty() {
        ready = false;
    }
    if diagnostics.iter().any(|d| {
        matches!(
            d.state,
            State::ApprovalStale | State::InvalidInput | State::AcceptanceFailed
        )
    }) {
        ready = false;
    }

    let summary = ConvergenceSummary {
        round: inputs.previous_reports.len() + 1,
        previous_reports: inputs.previous_reports.len(),
        initial_findings,
        resolved,
        unresolved: current_map.len(),
        recurring,
        duplicate,
        new_findings,
        follow_up_transfers,
        residual_risks,
        severity_trend: SeverityTrend {
            error: error_delta,
            warning: warning_delta,
            info: info_delta,
            direction,
        },
        minor_churn,
        decision: if ready {
            ConvergenceDecision::MergeReady
        } else {
            ConvergenceDecision::NotReady
        },
        blocking_findings,
        unapproved_major,
        accepted_residual_risks,
        rejected_waivers,
        freeze: freeze_summary,
        final_review,
    };

    report.diagnostics.extend(diagnostics);
    report
        .diagnostics
        .sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
    report.diagnostics.dedup();
    report.summary = crate::report::summarize(report.command, &report.diagnostics);
    // Keep the finding view consistent with the final diagnostics: states may
    // have been changed and convergence diagnostics appended above.
    report.findings = findings_from_diagnostics(&report.diagnostics);
    report.convergence = Some(summary);
}

fn entry_pin_matches(
    entry_head: &str,
    entry_digest: &str,
    current_head: &str,
    current_digest: &str,
) -> bool {
    entry_head == current_head && entry_digest == current_digest
}

#[allow(clippy::too_many_arguments)]
fn entry_pin_stale(
    kind: &str,
    finding_id: &str,
    entry_head: &str,
    entry_digest: &str,
    current_head: &str,
    current_digest: &str,
) -> Diagnostic {
    Diagnostic::new(
        rules::FOLLOWUP_STALE,
        Severity::Error,
        State::ApprovalStale,
        None,
        format!(
            "{kind} for finding {finding_id} pins HEAD {entry_head} / contract {entry_digest}, but the candidate is HEAD {current_head} / contract {current_digest}"
        ),
        "a disposition copied from an older record is never inherited by a later HEAD or contract",
        "regenerate the convergence record for this HEAD and contract",
    )
}

fn severity_counts<'a>(findings: impl Iterator<Item = &'a Finding>) -> (usize, usize, usize) {
    let mut error = 0;
    let mut warning = 0;
    let mut info = 0;
    for finding in findings {
        match finding.severity {
            Severity::Error => error += 1,
            Severity::Warning => warning += 1,
            Severity::Info => info += 1,
        }
    }
    (error, warning, info)
}
