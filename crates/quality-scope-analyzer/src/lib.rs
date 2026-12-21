//! Deterministic analysis engine.
//!
//! The engine consumes a validated contract and an observed Git change set,
//! then (for convergence) a machine-readable evidence file and an optional
//! approval record. It never infers intent, never scores code quality and
//! never treats missing, stale or unsupported input as success.

pub mod approval;
pub mod convergence;
pub mod diagnostic;
pub mod engine;
pub mod evidence;
pub mod report;
pub mod rules;

pub use approval::{Approval, ApprovalError, APPROVAL_SCHEMA_VERSION};
pub use convergence::{
    attach_convergence, classify_path, finding_id, findings_from_diagnostics, ChangeClass,
    ConvergenceDecision, ConvergenceError, ConvergenceInputs, ConvergenceRecord,
    ConvergenceSummary, FinalReviewSummary, Finding, FollowUp, FreezeEscape, FreezeInput,
    FreezeSummary, PreviousReport, ResidualRisk, SeverityTrend, TransferDisposition,
    TrendDirection, CONVERGENCE_RECORD_SCHEMA_VERSION, PREVIOUS_REPORT_SCHEMA_VERSION,
};
pub use diagnostic::{Diagnostic, Severity, State};
pub use engine::{
    changed_manifests, check, check_with_candidate, converge, converge_with_candidate, Request,
};
pub use evidence::{CheckEvidence, CheckStatus, Evidence, EvidenceError, EVIDENCE_SCHEMA_VERSION};
pub use report::{
    ApprovalSummary, ChangeSummary, CommandKind, ContractInfo, Counts, EvidenceSummary, Report,
    Summary, TargetInfo, ToolInfo, REPORT_SCHEMA_VERSION,
};
