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
