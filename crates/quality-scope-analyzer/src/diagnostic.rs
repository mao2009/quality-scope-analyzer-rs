//! Diagnostics and the overall result state.

use serde::{Deserialize, Serialize};

/// Overall result state.
///
/// The variants are ordered from most to least severe for summary
/// precedence. A summary state is the most severe state contributed by any
/// diagnostic (or PASS / CONVERGENCE_ELIGIBLE when there are none).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum State {
    InvalidInput,
    ScopeViolation,
    EvidenceMissing,
    EvidenceStale,
    AcceptanceFailed,
    ApprovalStale,
    ApprovalRequired,
    ConvergenceEligible,
    /// An exception (budget/manifest/binary) was approved. Informational;
    /// it never blocks convergence.
    ApprovalSatisfied,
    Pass,
}

impl State {
    /// Lower rank wins when several diagnostics contribute states.
    pub fn rank(self) -> u8 {
        match self {
            Self::InvalidInput => 0,
            Self::ScopeViolation => 1,
            Self::EvidenceMissing => 2,
            Self::EvidenceStale => 3,
            Self::AcceptanceFailed => 4,
            Self::ApprovalStale => 5,
            Self::ApprovalRequired => 6,
            Self::ConvergenceEligible => 7,
            Self::ApprovalSatisfied => 8,
            Self::Pass => 9,
        }
    }

    /// Documented process exit code for this state.
    pub fn exit_code(self) -> i32 {
        match self {
            Self::Pass | Self::ConvergenceEligible | Self::ApprovalSatisfied => 0,
            Self::ScopeViolation
            | Self::EvidenceMissing
            | Self::EvidenceStale
            | Self::AcceptanceFailed => 1,
            Self::InvalidInput => 2,
            Self::ApprovalStale | Self::ApprovalRequired => 3,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidInput => "INVALID_INPUT",
            Self::ScopeViolation => "SCOPE_VIOLATION",
            Self::EvidenceMissing => "EVIDENCE_MISSING",
            Self::EvidenceStale => "EVIDENCE_STALE",
            Self::AcceptanceFailed => "ACCEPTANCE_FAILED",
            Self::ApprovalStale => "APPROVAL_STALE",
            Self::ApprovalRequired => "APPROVAL_REQUIRED",
            Self::ConvergenceEligible => "CONVERGENCE_ELIGIBLE",
            Self::ApprovalSatisfied => "APPROVAL_SATISFIED",
            Self::Pass => "PASS",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub rule_id: String,
    pub severity: Severity,
    pub state: State,
    pub path: Option<String>,
    /// Stable subject of the diagnostic (a check id or contract field), when
    /// one exists. It is part of the finding identity; it is never prose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    pub message: String,
    pub reason: String,
    pub action: String,
}

impl Diagnostic {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rule_id: &'static str,
        severity: Severity,
        state: State,
        path: Option<&str>,
        message: impl Into<String>,
        reason: impl Into<String>,
        action: impl Into<String>,
    ) -> Self {
        Self {
            rule_id: rule_id.to_string(),
            severity,
            state,
            path: path.map(ToString::to_string),
            subject: None,
            message: message.into(),
            reason: reason.into(),
            action: action.into(),
        }
    }

    /// Attach the stable subject used for finding identity (a check id or a
    /// contract field name).
    pub fn with_subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    /// Deterministic ordering key: rule id, path, message, state.
    pub fn sort_key(&self) -> (&str, &str, &str, u8) {
        (
            &self.rule_id,
            self.path.as_deref().unwrap_or(""),
            &self.message,
            self.state.rank(),
        )
    }
}
