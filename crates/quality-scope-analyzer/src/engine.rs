//! Scope, budget, acceptance and convergence evaluation.

use std::collections::BTreeSet;

use quality_scope_adapter_git::ChangeSet;
use quality_scope_contract::{compare::find_weakenings, paths, Contract};

use crate::approval::Approval;
use crate::diagnostic::{Diagnostic, Severity, State};
use crate::evidence::{CheckStatus, Evidence};
use crate::report::{
    contract_info, summarize, ApprovalSummary, ChangeSummary, CommandKind, EvidenceSummary, Report,
    TargetInfo,
};
use crate::rules;

/// Everything the engine needs for one evaluation.
pub struct Request<'a> {
    pub contract: &'a Contract,
    pub contract_path: String,
    pub contract_digest: String,
    pub base_requested: String,
    pub head_requested: String,
    pub changes: &'a ChangeSet,
}

struct Evaluation {
    diagnostics: Vec<Diagnostic>,
    approval_needed: bool,
}

/// Scope and budget check only. Never declares convergence.
pub fn check(request: &Request<'_>) -> Report {
    let mut evaluation = evaluate_changes(request);
    if evaluation.approval_needed {
        evaluation.diagnostics.push(Diagnostic::new(
            rules::APPROVAL_REQUIRED,
            Severity::Warning,
            State::ApprovalRequired,
            None,
            "approval is required before convergence",
            "a budget, dependency-manifest, binary change or contract policy requires an explicit approval",
            "review the change and supply an approval record for this HEAD and contract, or reduce the change",
        ));
    }
    build_report(
        request,
        CommandKind::Check,
        evaluation.diagnostics,
        None,
        None,
    )
}

/// Scope and budget check that also compares `candidate` with the trusted
/// contract in `request`. The request must already use the trusted contract:
/// a candidate contract is never the evaluation policy.
pub fn check_with_candidate(
    request: &Request<'_>,
    candidate: &Contract,
    candidate_path: &str,
) -> Report {
    let report = check(request);
    with_candidate_comparison(
        report,
        CommandKind::Check,
        request.contract,
        candidate,
        candidate_path,
    )
}

/// Full convergence evaluation with evidence and an optional approval, plus
/// the trusted-vs-candidate contract comparison.
pub fn converge_with_candidate(
    request: &Request<'_>,
    evidence: Option<&Evidence>,
    approval: Option<&Approval>,
    candidate: &Contract,
    candidate_path: &str,
) -> Report {
    let report = converge(request, evidence, approval);
    with_candidate_comparison(
        report,
        CommandKind::Converge,
        request.contract,
        candidate,
        candidate_path,
    )
}

/// Append conservative contract-weakening diagnostics to an existing report.
///
/// A weakening is never a pass and is never resolved by an unauthenticated
/// approval record in the same run: it is handed to owner review.
fn with_candidate_comparison(
    mut report: Report,
    command: CommandKind,
    trusted: &Contract,
    candidate: &Contract,
    candidate_path: &str,
) -> Report {
    let weakenings = find_weakenings(trusted, candidate);
    if weakenings.is_empty() {
        return report;
    }
    for weakening in weakenings {
        report.diagnostics.push(Diagnostic::new(
            rules::CONTRACT_WEAKENED,
            Severity::Error,
            State::ApprovalRequired,
            None,
            format!(
                "candidate contract {candidate_path} weakens the trusted contract ({})",
                weakening.field
            ),
            weakening.detail,
            "obtain owner review of the contract change; do not treat the candidate contract as trusted",
        )
        .with_subject(weakening.field));
    }
    report
        .diagnostics
        .sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
    report.diagnostics.dedup();
    report.summary = summarize(command, &report.diagnostics);
    report
}

/// Full convergence evaluation with evidence and an optional approval.
pub fn converge(
    request: &Request<'_>,
    evidence: Option<&Evidence>,
    approval: Option<&Approval>,
) -> Report {
    let mut evaluation = evaluate_changes(request);
    evaluate_evidence(request, evidence, &mut evaluation.diagnostics);

    let mut approval_satisfied = false;
    if let Some(approval) = approval {
        let mut stale = false;
        if approval.head_sha != request.changes.head_sha {
            stale = true;
            evaluation.diagnostics.push(Diagnostic::new(
                rules::APPROVAL_HEAD_MISMATCH,
                Severity::Error,
                State::ApprovalStale,
                None,
                format!(
                    "approval targets HEAD {} but the candidate HEAD is {}",
                    approval.head_sha, request.changes.head_sha
                ),
                "an approval is never inherited by a later HEAD",
                "re-review the new HEAD and obtain a new approval",
            ));
        }
        if approval.contract_digest != request.contract_digest {
            stale = true;
            evaluation.diagnostics.push(Diagnostic::new(
                rules::APPROVAL_CONTRACT_MISMATCH,
                Severity::Error,
                State::ApprovalStale,
                None,
                format!(
                    "approval targets contract {} but the candidate contract is {}",
                    approval.contract_digest, request.contract_digest
                ),
                "an approval is never inherited by a different contract",
                "re-review the contract change and obtain a new approval",
            ));
        }
        approval_satisfied = !stale;
    }

    if approval_satisfied {
        // The approval resolves the budget/manifest/binary exceptions, so
        // they must no longer dictate APPROVAL_REQUIRED. They stay visible
        // as informational diagnostics.
        for diagnostic in &mut evaluation.diagnostics {
            if diagnostic.state == State::ApprovalRequired
                && is_approvable_exception(&diagnostic.rule_id)
            {
                diagnostic.state = State::ApprovalSatisfied;
                diagnostic.severity = Severity::Info;
            }
        }
    }

    if evaluation.approval_needed && !approval_satisfied && approval.is_none() {
        evaluation.diagnostics.push(Diagnostic::new(
            rules::APPROVAL_MISSING,
            Severity::Warning,
            State::ApprovalRequired,
            None,
            "approval is required but no approval record was supplied",
            "a budget, dependency-manifest, binary change or contract policy requires an explicit approval",
            "provide an approval record for this HEAD and contract, or reduce the change",
        ));
    }

    build_report(
        request,
        CommandKind::Converge,
        evaluation.diagnostics,
        evidence,
        approval,
    )
}

/// Sorted dependency-manifest paths touched by the change (both rename
/// endpoints). This is file identity only: no dependency semantics.
pub fn changed_manifests(contract: &Contract, changes: &ChangeSet) -> Vec<String> {
    let mut manifests = BTreeSet::new();
    for file in &changes.files {
        for endpoint in file.endpoints() {
            if paths::matches_any(&contract.change.dependency_manifests, endpoint.path) {
                manifests.insert(endpoint.path.to_string());
            }
        }
    }
    manifests.into_iter().collect()
}

fn evaluate_changes(request: &Request<'_>) -> Evaluation {
    let contract = request.contract;
    let changes = request.changes;
    let mut diagnostics = Vec::new();
    let mut approval_needed = false;

    for file in &changes.files {
        for endpoint in file.endpoints() {
            let path = endpoint.path;
            if !paths::is_valid_repo_path(path) {
                diagnostics.push(Diagnostic::new(
                    rules::GIT_MALFORMED_DIFF,
                    Severity::Error,
                    State::InvalidInput,
                    Some(path),
                    format!("Git reported an unsupported path ({})", endpoint.role),
                    "paths must be repository-relative POSIX paths without '..' or backslashes",
                    "fix the repository path or the Git input; do not ignore this change",
                ));
                continue;
            }
            if paths::matches_any(&contract.change.forbidden_paths, path) {
                diagnostics.push(Diagnostic::new(
                    rules::SCOPE_FORBIDDEN,
                    Severity::Error,
                    State::ScopeViolation,
                    Some(path),
                    format!("forbidden path changed ({})", endpoint.role),
                    "change.forbidden_paths always wins over allowed_paths",
                    "revert the change, or change the contract through an owner-approved contract update",
                ));
            } else if !paths::matches_any(&contract.change.allowed_paths, path) {
                diagnostics.push(Diagnostic::new(
                    rules::SCOPE_OUTSIDE_ALLOWED,
                    Severity::Error,
                    State::ScopeViolation,
                    Some(path),
                    format!("path is outside the allowed scope ({})", endpoint.role),
                    "the change is not covered by change.allowed_paths",
                    "revert the change, or add the path to the contract with owner approval",
                ));
            }
        }

        if !contract.change.allow_dependency_manifest_changes {
            if let Some(manifest) = file.endpoints().into_iter().find(|endpoint| {
                paths::matches_any(&contract.change.dependency_manifests, endpoint.path)
            }) {
                approval_needed = true;
                diagnostics.push(Diagnostic::new(
                    rules::SCOPE_MANIFEST_CHANGED,
                    Severity::Warning,
                    State::ApprovalRequired,
                    Some(manifest.path),
                    format!("dependency manifest changed ({})", manifest.role),
                    "dependency-manifest changes require review unless the contract explicitly permits them; this tool does not analyze dependency semantics",
                    "review the dependency change and supply an approval, or permit it in a trusted contract",
                ));
            }
        }
    }

    for path in &changes.binary_files {
        approval_needed = true;
        diagnostics.push(Diagnostic::new(
            rules::SCOPE_BINARY_CHANGED,
            Severity::Warning,
            State::ApprovalRequired,
            Some(path),
            "binary file changed; line counts are unavailable",
            "a binary diff cannot be measured against the line budget",
            "review the binary change and supply an approval, or avoid binary changes",
        ));
    }

    let max = &contract.change;
    if changes.changed_files() as u64 > max.max_changed_files {
        approval_needed = true;
        diagnostics.push(Diagnostic::new(
            rules::BUDGET_CHANGED_FILES,
            Severity::Warning,
            State::ApprovalRequired,
            None,
            format!(
                "changed files {} exceed the budget {}",
                changes.changed_files(),
                max.max_changed_files
            ),
            "the change exceeds the contract's file-count budget; this is not by itself a quality judgment",
            "split or reduce the change, or obtain an approval for the larger change",
        ));
    }
    if changes.added_lines > max.max_added_lines {
        approval_needed = true;
        diagnostics.push(Diagnostic::new(
            rules::BUDGET_ADDED_LINES,
            Severity::Warning,
            State::ApprovalRequired,
            None,
            format!(
                "added lines {} exceed the budget {}",
                changes.added_lines, max.max_added_lines
            ),
            "the change exceeds the contract's added-line budget; this is not by itself a quality judgment",
            "split or reduce the change, or obtain an approval for the larger change",
        ));
    }
    if changes.deleted_lines > max.max_deleted_lines {
        approval_needed = true;
        diagnostics.push(Diagnostic::new(
            rules::BUDGET_DELETED_LINES,
            Severity::Warning,
            State::ApprovalRequired,
            None,
            format!(
                "deleted lines {} exceed the budget {}",
                changes.deleted_lines, max.max_deleted_lines
            ),
            "the change exceeds the contract's deleted-line budget; this is not by itself a quality judgment",
            "split or reduce the change, or obtain an approval for the larger change",
        ));
    }

    if contract.approval.required || contract.convergence.require_approval {
        approval_needed = true;
    }

    Evaluation {
        diagnostics,
        approval_needed,
    }
}

fn evaluate_evidence(
    request: &Request<'_>,
    evidence: Option<&Evidence>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(evidence) = evidence else {
        for id in &request.contract.checks.required {
            diagnostics.push(missing_evidence(id));
        }
        return;
    };

    if evidence.head_sha != request.changes.head_sha {
        diagnostics.push(Diagnostic::new(
            rules::EVIDENCE_HEAD_MISMATCH,
            Severity::Error,
            State::EvidenceStale,
            None,
            format!(
                "evidence targets HEAD {} but the candidate HEAD is {}",
                evidence.head_sha, request.changes.head_sha
            ),
            "evidence is only valid for the exact HEAD it was produced against",
            "rerun the checks on the candidate HEAD and provide fresh evidence",
        ));
    }
    if evidence.contract_digest != request.contract_digest {
        diagnostics.push(Diagnostic::new(
            rules::EVIDENCE_CONTRACT_MISMATCH,
            Severity::Error,
            State::EvidenceStale,
            None,
            format!(
                "evidence targets contract {} but the candidate contract is {}",
                evidence.contract_digest, request.contract_digest
            ),
            "evidence produced under a different contract cannot prove this contract's checks",
            "rerun the checks under the trusted contract and provide fresh evidence",
        ));
    }

    for id in &request.contract.checks.required {
        match evidence.check(id) {
            None => diagnostics.push(missing_evidence(id)),
            Some(check) if check.status != CheckStatus::Pass => {
                diagnostics.push(
                    Diagnostic::new(
                        rules::EVIDENCE_CHECK_FAILED,
                        Severity::Error,
                        State::AcceptanceFailed,
                        None,
                        format!(
                            "required check {id} did not pass (status: {})",
                            check.status.as_str()
                        ),
                        "every required check must have explicit passing evidence",
                        "fix the failure and provide fresh passing evidence for this HEAD",
                    )
                    .with_subject(id),
                );
            }
            Some(_) => {}
        }
    }
}

/// Exception rules that a valid approval can resolve.
fn is_approvable_exception(rule_id: &str) -> bool {
    matches!(
        rule_id,
        rules::SCOPE_MANIFEST_CHANGED
            | rules::SCOPE_BINARY_CHANGED
            | rules::BUDGET_CHANGED_FILES
            | rules::BUDGET_ADDED_LINES
            | rules::BUDGET_DELETED_LINES
    )
}

fn missing_evidence(id: &str) -> Diagnostic {
    Diagnostic::new(
        rules::EVIDENCE_MISSING,
        Severity::Error,
        State::EvidenceMissing,
        None,
        format!("required check evidence is missing: {id}"),
        "a required check without evidence is not a pass",
        "run the check on this exact HEAD and contract, then provide the evidence",
    )
    .with_subject(id)
}

fn build_report(
    request: &Request<'_>,
    command: CommandKind,
    diagnostics: Vec<Diagnostic>,
    evidence: Option<&Evidence>,
    approval: Option<&Approval>,
) -> Report {
    let contract = contract_info(
        &request.contract_path,
        &request.contract_digest,
        &request.contract.issue.id,
        request.contract.schema_version,
    );
    let base = TargetInfo {
        requested: request.base_requested.clone(),
        resolved: Some(request.changes.base_sha.clone()),
    };
    let head = TargetInfo {
        requested: request.head_requested.clone(),
        resolved: Some(request.changes.head_sha.clone()),
    };
    let changes = ChangeSummary::from_changes(
        request.changes,
        changed_manifests(request.contract, request.changes),
    );
    Report::new(
        command,
        contract,
        base,
        head,
        Some(changes),
        evidence.map(EvidenceSummary::from),
        approval.map(ApprovalSummary::from),
        diagnostics,
    )
}
