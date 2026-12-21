//! Stable rule identifiers.
//!
//! Rule ids are part of the machine-readable output contract: they are never
//! renumbered, and a removed rule is documented as retired rather than
//! reused for different semantics.

// Input / contract
pub const CONTRACT_INVALID: &str = "QSA-CONTRACT-001";
pub const CONTRACT_UNSUPPORTED_SCHEMA: &str = "QSA-CONTRACT-002";
// The candidate contract is weaker than the trusted contract.
pub const CONTRACT_WEAKENED: &str = "QSA-CONTRACT-003";
pub const GIT_ERROR: &str = "QSA-GIT-001";
pub const GIT_COMMIT_NOT_FOUND: &str = "QSA-GIT-002";
pub const GIT_MALFORMED_DIFF: &str = "QSA-GIT-003";
pub const EVIDENCE_INVALID: &str = "QSA-EVIDENCE-004";
pub const APPROVAL_INVALID: &str = "QSA-APPROVAL-004";

// Scope
pub const SCOPE_OUTSIDE_ALLOWED: &str = "QSA-SCOPE-001";
pub const SCOPE_FORBIDDEN: &str = "QSA-SCOPE-002";
pub const SCOPE_MANIFEST_CHANGED: &str = "QSA-SCOPE-003";
pub const SCOPE_BINARY_CHANGED: &str = "QSA-SCOPE-004";

// Budget
pub const BUDGET_CHANGED_FILES: &str = "QSA-BUDGET-001";
pub const BUDGET_ADDED_LINES: &str = "QSA-BUDGET-002";
pub const BUDGET_DELETED_LINES: &str = "QSA-BUDGET-003";

// Evidence
pub const EVIDENCE_MISSING: &str = "QSA-EVIDENCE-001";
pub const EVIDENCE_HEAD_MISMATCH: &str = "QSA-EVIDENCE-002";
pub const EVIDENCE_CONTRACT_MISMATCH: &str = "QSA-EVIDENCE-003";
pub const EVIDENCE_CHECK_FAILED: &str = "QSA-EVIDENCE-005";

// Approval
pub const APPROVAL_REQUIRED: &str = "QSA-APPROVAL-001";
pub const APPROVAL_MISSING: &str = "QSA-APPROVAL-002";
pub const APPROVAL_HEAD_MISMATCH: &str = "QSA-APPROVAL-003";
pub const APPROVAL_CONTRACT_MISMATCH: &str = "QSA-APPROVAL-005";

// Convergence history / follow-up / residual risk / freeze / final review
pub const CONVERGENCE_HISTORY_INVALID: &str = "QSA-CONVERGENCE-001";
pub const CONVERGENCE_RECORD_INVALID: &str = "QSA-CONVERGENCE-005";
pub const FOLLOWUP_INVALID: &str = "QSA-FOLLOWUP-001";
pub const FOLLOWUP_STALE: &str = "QSA-FOLLOWUP-002";
pub const FOLLOWUP_TARGET_UNAPPROVED: &str = "QSA-FOLLOWUP-003";
pub const FOLLOWUP_BLOCKING: &str = "QSA-FOLLOWUP-004";
pub const RESIDUAL_INVALID: &str = "QSA-RESIDUAL-001";
pub const RESIDUAL_BLOCKING: &str = "QSA-RESIDUAL-002";
pub const FREEZE_ESCAPE: &str = "QSA-FREEZE-001";
pub const FREEZE_FORBIDDEN: &str = "QSA-FREEZE-002";
pub const FREEZE_START_RELAXED: &str = "QSA-FREEZE-003";
pub const REVIEW_HEAD_MISMATCH: &str = "QSA-REVIEW-001";
