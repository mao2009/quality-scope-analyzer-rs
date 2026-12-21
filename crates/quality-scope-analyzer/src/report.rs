//! Versioned machine-readable report and human rendering.

use serde::Serialize;

use quality_scope_adapter_git::ChangeSet;

use crate::approval::Approval;
use crate::convergence::{findings_from_diagnostics, ConvergenceSummary, Finding};
use crate::diagnostic::{Diagnostic, Severity, State};
use crate::evidence::Evidence;

pub const REPORT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandKind {
    Check,
    Converge,
}

impl CommandKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Converge => "converge",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ToolInfo {
    pub name: String,
    pub version: String,
}

impl Default for ToolInfo {
    fn default() -> Self {
        Self {
            name: "quality-scope".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ContractInfo {
    pub path: String,
    pub digest: Option<String>,
    pub issue_id: Option<String>,
    pub schema_version: Option<u32>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TargetInfo {
    pub requested: String,
    pub resolved: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ChangeSummary {
    pub changed_files: usize,
    pub added_lines: u64,
    pub deleted_lines: u64,
    pub binary_files: usize,
    pub line_counts_complete: bool,
    /// Sorted paths that are dependency manifests, changed or renamed.
    pub dependency_manifests: Vec<String>,
}

impl ChangeSummary {
    pub fn from_changes(changes: &ChangeSet, dependency_manifests: Vec<String>) -> Self {
        Self {
            changed_files: changes.changed_files(),
            added_lines: changes.added_lines,
            deleted_lines: changes.deleted_lines,
            binary_files: changes.binary_files.len(),
            line_counts_complete: changes.line_counts_complete(),
            dependency_manifests,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EvidenceSummary {
    pub head_sha: String,
    pub contract_digest: String,
    pub check_ids: Vec<String>,
}

impl From<&Evidence> for EvidenceSummary {
    fn from(evidence: &Evidence) -> Self {
        Self {
            head_sha: evidence.head_sha.clone(),
            contract_digest: evidence.contract_digest.clone(),
            check_ids: evidence.sorted_check_ids(),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ApprovalSummary {
    pub head_sha: String,
    pub contract_digest: String,
    pub approved_by: String,
    pub authenticated: bool,
}

impl From<&Approval> for ApprovalSummary {
    fn from(approval: &Approval) -> Self {
        Self {
            head_sha: approval.head_sha.clone(),
            contract_digest: approval.contract_digest.clone(),
            approved_by: approval.approved_by.clone(),
            authenticated: approval.authenticated,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Counts {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Summary {
    pub state: State,
    pub exit_code: i32,
    pub counts: Counts,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Report {
    pub schema_version: u32,
    pub command: CommandKind,
    pub tool: ToolInfo,
    pub contract: ContractInfo,
    pub base: TargetInfo,
    pub head: TargetInfo,
    pub changes: Option<ChangeSummary>,
    pub evidence: Option<EvidenceSummary>,
    pub approval: Option<ApprovalSummary>,
    /// Findings derived from `diagnostics`, with stable identity.
    pub findings: Vec<Finding>,
    /// Round/convergence analysis, when history inputs were supplied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub convergence: Option<ConvergenceSummary>,
    pub summary: Summary,
    pub diagnostics: Vec<Diagnostic>,
}

impl Report {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        command: CommandKind,
        contract: ContractInfo,
        base: TargetInfo,
        head: TargetInfo,
        changes: Option<ChangeSummary>,
        evidence: Option<EvidenceSummary>,
        approval: Option<ApprovalSummary>,
        mut diagnostics: Vec<Diagnostic>,
    ) -> Self {
        diagnostics.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
        diagnostics.dedup();
        let findings = findings_from_diagnostics(&diagnostics);
        let summary = summarize(command, &diagnostics);
        Self {
            schema_version: REPORT_SCHEMA_VERSION,
            command,
            tool: ToolInfo::default(),
            contract,
            base,
            head,
            changes,
            evidence,
            approval,
            findings,
            convergence: None,
            summary,
            diagnostics,
        }
    }

    /// A fail-closed report for unreadable or unsupported input.
    pub fn invalid_input(
        command: CommandKind,
        contract: ContractInfo,
        base: TargetInfo,
        head: TargetInfo,
        rule_id: &'static str,
        message: impl Into<String>,
    ) -> Self {
        let diagnostic = Diagnostic::new(
            rule_id,
            Severity::Error,
            State::InvalidInput,
            None,
            message,
            "the input could not be validated; this tool fails closed",
            "fix the input and rerun; never treat this result as success",
        );
        Self::new(
            command,
            contract,
            base,
            head,
            None,
            None,
            None,
            vec![diagnostic],
        )
    }

    pub fn render_json(&self) -> String {
        // Serializing owned plain data cannot fail.
        serde_json::to_string_pretty(self).expect("report serialization")
    }

    pub fn render_human(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("quality-scope {}\n", self.command.as_str()));
        out.push_str(&format!("tool: {} {}\n", self.tool.name, self.tool.version));
        match &self.contract.digest {
            Some(digest) => out.push_str(&format!("contract: {} ({digest})\n", self.contract.path)),
            None => out.push_str(&format!("contract: {}\n", self.contract.path)),
        }
        if let Some(issue) = &self.contract.issue_id {
            out.push_str(&format!("issue: {issue}\n"));
        }
        out.push_str(&format!(
            "base: {}{}\n",
            self.base.requested,
            self.base
                .resolved
                .as_ref()
                .map(|sha| format!(" ({sha})"))
                .unwrap_or_default()
        ));
        out.push_str(&format!(
            "head: {}{}\n",
            self.head.requested,
            self.head
                .resolved
                .as_ref()
                .map(|sha| format!(" ({sha})"))
                .unwrap_or_default()
        ));
        if let Some(changes) = &self.changes {
            out.push_str(&format!(
                "changes: {} file(s), +{}/-{} line(s), {} binary, {} manifest(s)\n",
                changes.changed_files,
                changes.added_lines,
                changes.deleted_lines,
                changes.binary_files,
                changes.dependency_manifests.len()
            ));
        }
        if let Some(evidence) = &self.evidence {
            out.push_str(&format!(
                "evidence: head {} contract {} checks [{}]\n",
                evidence.head_sha,
                evidence.contract_digest,
                evidence.check_ids.join(", ")
            ));
        }
        if let Some(approval) = &self.approval {
            out.push_str(&format!(
                "approval: head {} contract {} by {}{}\n",
                approval.head_sha,
                approval.contract_digest,
                approval.approved_by,
                if approval.authenticated {
                    ""
                } else {
                    " (UNAUTHENTICATED; enforce approval externally)"
                }
            ));
        }
        if let Some(convergence) = &self.convergence {
            out.push_str(&format!(
                "convergence: round {} ({} previous), decision {}, new {} resolved {} recurring {} duplicate {} unresolved {}\n",
                convergence.round,
                convergence.previous_reports,
                convergence.decision.as_str(),
                convergence.new_findings,
                convergence.resolved,
                convergence.recurring,
                convergence.duplicate,
                convergence.unresolved,
            ));
            out.push_str(&format!(
                "severity trend: error {:+}, warning {:+}, info {:+} ({})\n",
                convergence.severity_trend.error,
                convergence.severity_trend.warning,
                convergence.severity_trend.info,
                convergence.severity_trend.direction.as_str(),
            ));
            out.push_str(&format!(
                "follow-ups: {} transfer(s), {} residual risk(s), minor churn: {}\n",
                convergence.follow_up_transfers,
                convergence.residual_risks,
                convergence.minor_churn,
            ));
            if let Some(freeze) = &convergence.freeze {
                out.push_str(&format!(
                    "freeze: since {}, {} escape(s), docs-only {}, tests-only {}\n",
                    freeze.since.as_deref().unwrap_or("<base>"),
                    freeze.escapes.len(),
                    freeze.docs_only,
                    freeze.tests_only,
                ));
            }
            if let Some(review) = &convergence.final_review {
                out.push_str(&format!(
                    "final review: {} (matches HEAD: {})\n",
                    review.head_sha, review.matches_head
                ));
            }
        }
        if !self.diagnostics.is_empty() {
            out.push('\n');
        }
        for diagnostic in &self.diagnostics {
            out.push_str(&format!(
                "[{}] {} {}",
                diagnostic.severity.as_str().to_uppercase(),
                diagnostic.rule_id,
                diagnostic.state.as_str()
            ));
            if let Some(path) = &diagnostic.path {
                out.push_str(&format!(" {path}"));
            }
            out.push_str(&format!(": {}\n", diagnostic.message));
            out.push_str(&format!("  reason: {}\n", diagnostic.reason));
            out.push_str(&format!("  action: {}\n", diagnostic.action));
        }
        out.push_str(&format!(
            "\nsummary: {} (exit {}); {} error(s), {} warning(s), {} info\n",
            self.summary.state.as_str(),
            self.summary.exit_code,
            self.summary.counts.errors,
            self.summary.counts.warnings,
            self.summary.counts.infos
        ));
        out
    }
}

pub(crate) fn summarize(command: CommandKind, diagnostics: &[Diagnostic]) -> Summary {
    let mut state = match command {
        CommandKind::Check => State::Pass,
        CommandKind::Converge => State::ConvergenceEligible,
    };
    for diagnostic in diagnostics {
        if diagnostic.state.rank() < state.rank() {
            state = diagnostic.state;
        }
    }
    let mut counts = Counts {
        errors: 0,
        warnings: 0,
        infos: 0,
    };
    for diagnostic in diagnostics {
        match diagnostic.severity {
            Severity::Error => counts.errors += 1,
            Severity::Warning => counts.warnings += 1,
            Severity::Info => counts.infos += 1,
        }
    }
    Summary {
        state,
        exit_code: state.exit_code(),
        counts,
    }
}

impl ContractInfo {
    /// Contract info when the contract could not be loaded or validated.
    pub fn unloaded(path: &str) -> Self {
        Self {
            path: path.to_string(),
            digest: None,
            issue_id: None,
            schema_version: None,
        }
    }
}

impl TargetInfo {
    /// A revision that was requested but not (yet) resolved.
    pub fn requested(rev: &str) -> Self {
        Self {
            requested: rev.to_string(),
            resolved: None,
        }
    }

    /// A revision resolved to a full commit id.
    pub fn resolved(rev: &str, sha: &str) -> Self {
        Self {
            requested: rev.to_string(),
            resolved: Some(sha.to_string()),
        }
    }
}

/// Build the standard contract info for a successfully loaded contract.
pub fn contract_info(
    path: &str,
    digest: &str,
    issue_id: &str,
    schema_version: u32,
) -> ContractInfo {
    ContractInfo {
        path: path.to_string(),
        digest: Some(digest.to_string()),
        issue_id: Some(issue_id.to_string()),
        schema_version: Some(schema_version),
    }
}
