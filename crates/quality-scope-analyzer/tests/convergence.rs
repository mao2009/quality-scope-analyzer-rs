//! Convergence history, finding identity, follow-up transfer, residual risk,
//! release freeze and final-review checks.

use quality_scope_adapter_git::{ChangeSet, ChangeStatus, ChangedFile};
use quality_scope_analyzer::convergence::{
    attach_convergence, finding_id, findings_from_diagnostics, ChangeClass, ConvergenceDecision,
    ConvergenceInputs, ConvergenceRecord, FollowUp, FreezeInput, PreviousReport, ResidualRisk,
    TransferDisposition,
};
use quality_scope_analyzer::diagnostic::{Diagnostic, Severity, State};
use quality_scope_analyzer::report::{contract_info, CommandKind, Report, TargetInfo};
use quality_scope_analyzer::rules;
use quality_scope_contract::Contract;

const CONTRACT: &str = r#"
schema_version = 1

[issue]
id = "5"

[change]
allowed_paths = ["src/**", "docs/**", "tests/**", "assets/**", "Cargo.toml"]
max_changed_files = 10
max_added_lines = 10
max_deleted_lines = 10

[checks]
required = ["test"]
"#;

fn sha(byte: char) -> String {
    byte.to_string().repeat(40)
}

fn head() -> String {
    sha('a')
}

fn digest() -> String {
    format!("sha256:{}", "b".repeat(64))
}

fn contract(extra: &str) -> Contract {
    Contract::parse(&format!("{CONTRACT}{extra}")).expect("contract")
}

fn diagnostic(
    rule_id: &'static str,
    severity: Severity,
    state: State,
    path: Option<&str>,
) -> Diagnostic {
    Diagnostic::new(
        rule_id, severity, state, path, "message", "reason", "action",
    )
}

fn report(diagnostics: Vec<Diagnostic>) -> Report {
    Report::new(
        CommandKind::Converge,
        contract_info("quality-scope.toml", &digest(), "5", 1),
        TargetInfo::resolved("base", &sha('b')),
        TargetInfo::resolved("head", &head()),
        None,
        None,
        None,
        diagnostics,
    )
}

fn record(follow_ups: Vec<FollowUp>, residual_risks: Vec<ResidualRisk>) -> ConvergenceRecord {
    ConvergenceRecord {
        schema_version: 1,
        head_sha: head(),
        contract_digest: digest(),
        follow_ups,
        residual_risks,
    }
}

fn follow_up(finding_id: &str, target: &str) -> FollowUp {
    FollowUp {
        finding_id: finding_id.to_string(),
        disposition: TransferDisposition::Transferred,
        owner: "owner".to_string(),
        reason: "scheduled for the next release".to_string(),
        target_issue: target.to_string(),
        expires_at: None,
        head_sha: head(),
        contract_digest: digest(),
    }
}

fn residual(finding_id: &str) -> ResidualRisk {
    ResidualRisk {
        finding_id: finding_id.to_string(),
        approval_id: "APV-1".to_string(),
        scope: "release-0.2".to_string(),
        approved_by: "owner".to_string(),
        reason: "accepted residual risk".to_string(),
        expires_at: None,
        head_sha: head(),
        contract_digest: digest(),
    }
}

fn attached(report: &mut Report, contract: &Contract, inputs: &ConvergenceInputs<'_>) {
    attach_convergence(report, contract, inputs);
}

fn warning_report() -> (Report, String) {
    let diagnostic = diagnostic(
        rules::BUDGET_ADDED_LINES,
        Severity::Warning,
        State::ApprovalRequired,
        None,
    );
    let id = quality_scope_analyzer::convergence::Finding::from_diagnostic(&diagnostic).id;
    (report(vec![diagnostic]), id)
}

fn change_set(paths: &[&str]) -> ChangeSet {
    let files: Vec<ChangedFile> = paths
        .iter()
        .map(|path| ChangedFile {
            status: ChangeStatus::Modified,
            path: (*path).to_string(),
            previous_path: None,
            added_lines: Some(1),
            deleted_lines: Some(0),
        })
        .collect();
    ChangeSet {
        base_sha: sha('b'),
        head_sha: head(),
        added_lines: files.len() as u64,
        deleted_lines: 0,
        binary_files: Vec::new(),
        files,
    }
}

#[test]
fn finding_identity_ignores_prose_and_uses_stable_fields() {
    let one = Diagnostic::new(
        rules::SCOPE_OUTSIDE_ALLOWED,
        Severity::Error,
        State::ScopeViolation,
        Some("src/a.rs"),
        "first wording",
        "reason one",
        "action one",
    );
    let two = Diagnostic::new(
        rules::SCOPE_OUTSIDE_ALLOWED,
        Severity::Error,
        State::ScopeViolation,
        Some("src/a.rs"),
        "totally different wording",
        "reason two",
        "action two",
    );
    let same = quality_scope_analyzer::convergence::Finding::from_diagnostic(&one);
    assert_eq!(
        same.id,
        quality_scope_analyzer::convergence::Finding::from_diagnostic(&two).id
    );

    let other_path = Diagnostic::new(
        rules::SCOPE_OUTSIDE_ALLOWED,
        Severity::Error,
        State::ScopeViolation,
        Some("src/b.rs"),
        "first wording",
        "reason one",
        "action one",
    );
    assert_ne!(
        same.id,
        quality_scope_analyzer::convergence::Finding::from_diagnostic(&other_path).id
    );

    let with_subject = one.clone().with_subject("test");
    assert_ne!(
        same.id,
        quality_scope_analyzer::convergence::Finding::from_diagnostic(&with_subject).id
    );
    assert_eq!(
        same.id,
        finding_id(rules::SCOPE_OUTSIDE_ALLOWED, "src/a.rs", &[])
    );
}

#[test]
fn old_v1_report_without_findings_is_accepted() {
    let old = PreviousReport::parse(include_str!("fixtures/opendumper/round-1.json"))
        .expect("legacy report");
    let findings = old.effective_findings().expect("derived findings");
    assert_eq!(findings.len(), 2);
    assert!(findings
        .iter()
        .any(|f| f.rule_id == rules::SCOPE_OUTSIDE_ALLOWED));
}

#[test]
fn opendumper_history_is_classified() {
    let mut report = report(vec![diagnostic(
        rules::BUDGET_ADDED_LINES,
        Severity::Warning,
        State::ApprovalRequired,
        None,
    )]);
    let contract = contract("");
    let previous_reports: Vec<PreviousReport> = [
        include_str!("fixtures/opendumper/round-1.json"),
        include_str!("fixtures/opendumper/round-2.json"),
        include_str!("fixtures/opendumper/round-3.json"),
    ]
    .iter()
    .map(|text| PreviousReport::parse(text).expect("fixture"))
    .collect();
    attached(
        &mut report,
        &contract,
        &ConvergenceInputs {
            previous_reports: &previous_reports,
            ..ConvergenceInputs::default()
        },
    );
    let summary = report.convergence.as_ref().unwrap();
    assert_eq!(summary.round, 4);
    assert_eq!(summary.previous_reports, 3);
    assert_eq!(summary.initial_findings, 2);
    assert_eq!(summary.resolved, 3);
    assert_eq!(summary.unresolved, 1);
    assert_eq!(summary.recurring, 1);
    assert_eq!(summary.duplicate, 1);
    assert_eq!(summary.new_findings, 0);
    assert_eq!(summary.severity_trend.error, 0);
    assert_eq!(summary.severity_trend.warning, 0);
    assert_eq!(summary.severity_trend.info, -1);
    assert!(summary.minor_churn);
    assert_eq!(summary.decision, ConvergenceDecision::NotReady);
}

#[test]
fn merge_ready_requires_no_blocking_or_unapproved_major() {
    let contract = contract("");
    let mut blocked = report(vec![diagnostic(
        rules::SCOPE_OUTSIDE_ALLOWED,
        Severity::Error,
        State::ScopeViolation,
        Some("src/a.rs"),
    )]);
    attached(&mut blocked, &contract, &ConvergenceInputs::default());
    let summary = blocked.convergence.as_ref().unwrap();
    assert_eq!(summary.decision, ConvergenceDecision::NotReady);
    assert_eq!(summary.blocking_findings.len(), 1);

    let (mut major, id) = warning_report();
    attached(&mut major, &contract, &ConvergenceInputs::default());
    let summary = major.convergence.as_ref().unwrap();
    assert_eq!(summary.decision, ConvergenceDecision::NotReady);
    assert_eq!(summary.unapproved_major, vec![id.clone()]);

    let transfers = record(vec![follow_up(&id, "6")], vec![]);
    let (mut transferred, _) = warning_report();
    attached(
        &mut transferred,
        &contract,
        &ConvergenceInputs {
            record: Some(&transfers),
            ..ConvergenceInputs::default()
        },
    );
    let summary = transferred.convergence.as_ref().unwrap();
    assert_eq!(summary.decision, ConvergenceDecision::MergeReady);
    assert_eq!(summary.follow_up_transfers, 1);
    // The finding stays visible at its original severity.
    assert!(transferred
        .findings
        .iter()
        .any(|f| f.id == id && f.severity == Severity::Warning));
    assert_eq!(transferred.summary.exit_code, 0);
}

#[test]
fn residual_risk_is_recorded_but_never_resolves_a_blocker() {
    let contract = contract("");
    let (mut minor, id) = warning_report();
    let risks = record(vec![], vec![residual(&id)]);
    attached(
        &mut minor,
        &contract,
        &ConvergenceInputs {
            record: Some(&risks),
            ..ConvergenceInputs::default()
        },
    );
    let summary = minor.convergence.as_ref().unwrap();
    assert_eq!(summary.decision, ConvergenceDecision::MergeReady);
    assert_eq!(summary.residual_risks, 1);
    assert_eq!(summary.accepted_residual_risks, vec![id.clone()]);
    assert_eq!(summary.unresolved, 1);

    let error = diagnostic(
        rules::SCOPE_OUTSIDE_ALLOWED,
        Severity::Error,
        State::ScopeViolation,
        Some("src/a.rs"),
    );
    let error_id = quality_scope_analyzer::convergence::Finding::from_diagnostic(&error).id;
    let mut blocked = report(vec![error]);
    let risks = record(vec![], vec![residual(&error_id)]);
    attached(
        &mut blocked,
        &contract,
        &ConvergenceInputs {
            record: Some(&risks),
            ..ConvergenceInputs::default()
        },
    );
    let summary = blocked.convergence.as_ref().unwrap();
    assert_eq!(summary.decision, ConvergenceDecision::NotReady);
    assert!(summary.accepted_residual_risks.is_empty());
    assert_eq!(summary.rejected_waivers, vec![error_id.clone()]);
    assert_eq!(summary.blocking_findings, [error_id]);
}

#[test]
fn per_entry_pins_must_match_the_current_head_and_contract() {
    let contract = contract("");
    let (mut report, id) = warning_report();

    let mut entry = follow_up(&id, "6");
    entry.head_sha = sha('c');
    let transfer_record = record(vec![entry], vec![]);
    attached(
        &mut report,
        &contract,
        &ConvergenceInputs {
            record: Some(&transfer_record),
            ..ConvergenceInputs::default()
        },
    );
    let summary = report.convergence.as_ref().unwrap();
    assert_eq!(summary.decision, ConvergenceDecision::NotReady);
    assert_eq!(summary.follow_up_transfers, 0);
    assert_eq!(summary.rejected_waivers, vec![id.clone()]);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::FOLLOWUP_STALE));

    let (mut report, id) = warning_report();
    let mut risk = residual(&id);
    risk.contract_digest = format!("sha256:{}", "c".repeat(64));
    let risk_record = record(vec![], vec![risk]);
    attached(
        &mut report,
        &contract,
        &ConvergenceInputs {
            record: Some(&risk_record),
            ..ConvergenceInputs::default()
        },
    );
    let summary = report.convergence.as_ref().unwrap();
    assert_eq!(summary.decision, ConvergenceDecision::NotReady);
    assert_eq!(summary.residual_risks, 0);
    assert_eq!(summary.rejected_waivers, vec![id]);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::FOLLOWUP_STALE));
}

#[test]
fn follow_up_dispositions_are_counted_separately() {
    let contract = contract("");
    let transferred_diagnostic = diagnostic(
        rules::BUDGET_ADDED_LINES,
        Severity::Warning,
        State::ApprovalRequired,
        None,
    );
    let accepted_diagnostic = diagnostic(
        rules::BUDGET_CHANGED_FILES,
        Severity::Warning,
        State::ApprovalRequired,
        None,
    );
    let transferred_id =
        quality_scope_analyzer::convergence::Finding::from_diagnostic(&transferred_diagnostic).id;
    let accepted_id =
        quality_scope_analyzer::convergence::Finding::from_diagnostic(&accepted_diagnostic).id;
    let mut accepted = follow_up(&accepted_id, "6");
    accepted.disposition = TransferDisposition::Accepted;
    let record = record(vec![follow_up(&transferred_id, "6"), accepted], vec![]);
    let mut report = report(vec![transferred_diagnostic, accepted_diagnostic]);
    attached(
        &mut report,
        &contract,
        &ConvergenceInputs {
            record: Some(&record),
            ..ConvergenceInputs::default()
        },
    );
    let summary = report.convergence.as_ref().unwrap();
    assert_eq!(summary.follow_up_transfers, 1);
    assert_eq!(summary.residual_risks, 1);
    assert_eq!(summary.accepted_residual_risks, vec![accepted_id]);
    assert_eq!(summary.decision, ConvergenceDecision::MergeReady);
}

#[test]
fn findings_match_the_final_diagnostics() {
    let contract = contract("");
    let (mut report, id) = warning_report();
    let record = record(vec![follow_up(&id, "6")], vec![]);
    attached(
        &mut report,
        &contract,
        &ConvergenceInputs {
            record: Some(&record),
            final_review_head: Some(&sha('c')),
            ..ConvergenceInputs::default()
        },
    );
    assert_eq!(
        report.findings,
        findings_from_diagnostics(&report.diagnostics)
    );
    assert!(report
        .findings
        .iter()
        .any(|f| f.rule_id == rules::REVIEW_HEAD_MISMATCH));
}

#[test]
fn follow_up_consistency_is_enforced() {
    let contract = contract("\n[follow_ups]\nallowed_targets = [\"6\"]\n");

    let (mut unapproved, id) = warning_report();
    let bad_target = record(vec![follow_up(&id, "99")], vec![]);
    attached(
        &mut unapproved,
        &contract,
        &ConvergenceInputs {
            record: Some(&bad_target),
            ..ConvergenceInputs::default()
        },
    );
    assert!(unapproved
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::FOLLOWUP_TARGET_UNAPPROVED));
    assert_eq!(
        unapproved.convergence.as_ref().unwrap().decision,
        ConvergenceDecision::NotReady
    );

    let (mut unknown, _) = warning_report();
    let unknown_id = format!("qsf-{}", "0".repeat(32));
    let bad_finding = record(vec![follow_up(&unknown_id, "6")], vec![]);
    attached(
        &mut unknown,
        &contract,
        &ConvergenceInputs {
            record: Some(&bad_finding),
            ..ConvergenceInputs::default()
        },
    );
    assert!(unknown
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::FOLLOWUP_INVALID));

    let (mut stale, id) = warning_report();
    let mut stale_record = record(vec![follow_up(&id, "6")], vec![]);
    stale_record.head_sha = sha('c');
    attached(
        &mut stale,
        &contract,
        &ConvergenceInputs {
            record: Some(&stale_record),
            ..ConvergenceInputs::default()
        },
    );
    assert!(stale
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::FOLLOWUP_STALE));

    let error = diagnostic(
        rules::SCOPE_OUTSIDE_ALLOWED,
        Severity::Error,
        State::ScopeViolation,
        Some("src/a.rs"),
    );
    let error_id = quality_scope_analyzer::convergence::Finding::from_diagnostic(&error).id;
    let mut blocking = report(vec![error]);
    let blocked_transfer = record(vec![follow_up(&error_id, "6")], vec![]);
    attached(
        &mut blocking,
        &contract,
        &ConvergenceInputs {
            record: Some(&blocked_transfer),
            ..ConvergenceInputs::default()
        },
    );
    assert!(blocking
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::FOLLOWUP_BLOCKING));
    assert_eq!(
        blocking.convergence.as_ref().unwrap().decision,
        ConvergenceDecision::NotReady
    );
}

#[test]
fn record_validation_rejects_empty_owner() {
    let mut bad = follow_up("qsf-00000000000000000000000000000000", "6");
    bad.owner = "  ".to_string();
    let text = serde_json::to_string(&record(vec![bad], vec![])).unwrap();
    assert!(ConvergenceRecord::parse(&text).is_err());
}

#[test]
fn freeze_escapes_are_rejected_and_classified() {
    let freeze_contract =
        contract("\n[freeze]\nenabled = true\nallowed_paths = [\"docs/**\", \"tests/**\"]\n");
    let changes = change_set(&["docs/note.md", "src/lib.rs", "tests/a.rs"]);
    let mut frozen = report(vec![]);
    attached(
        &mut frozen,
        &freeze_contract,
        &ConvergenceInputs {
            freeze: Some(FreezeInput {
                since: Some(sha('b')),
                changes: &changes,
            }),
            ..ConvergenceInputs::default()
        },
    );
    let summary = frozen.convergence.as_ref().unwrap();
    let freeze = summary.freeze.as_ref().unwrap();
    assert_eq!(freeze.escapes.len(), 1);
    assert_eq!(freeze.escapes[0].path, "src/lib.rs");
    assert_eq!(freeze.escapes[0].class, ChangeClass::ProductCode);
    assert!(!freeze.docs_only);
    assert!(!freeze.tests_only);
    assert_eq!(summary.decision, ConvergenceDecision::NotReady);
    assert!(frozen
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::FREEZE_ESCAPE));

    // Docs-only escape: still an escape, but classified as documentation.
    let changes = change_set(&["docs/note.md"]);
    let strict = contract("\n[freeze]\nenabled = true\nallowed_paths = [\"release/**\"]\n");
    let mut docs = report(vec![]);
    attached(
        &mut docs,
        &strict,
        &ConvergenceInputs {
            freeze: Some(FreezeInput {
                since: None,
                changes: &changes,
            }),
            ..ConvergenceInputs::default()
        },
    );
    let freeze = docs.convergence.as_ref().unwrap().freeze.as_ref().unwrap();
    assert!(freeze.docs_only);
    assert_eq!(freeze.escapes.len(), 1);
    assert_eq!(freeze.escapes[0].class, ChangeClass::DocsOnly);

    // Tests-only change inside the allowed scope is not an escape.
    let changes = change_set(&["tests/a.rs"]);
    let mut tests = report(vec![]);
    attached(
        &mut tests,
        &freeze_contract,
        &ConvergenceInputs {
            freeze: Some(FreezeInput {
                since: None,
                changes: &changes,
            }),
            ..ConvergenceInputs::default()
        },
    );
    let summary = tests.convergence.as_ref().unwrap();
    assert!(summary.freeze.as_ref().unwrap().tests_only);
    assert!(summary.freeze.as_ref().unwrap().escapes.is_empty());
    assert_eq!(summary.decision, ConvergenceDecision::MergeReady);
}

#[test]
fn post_review_head_change_blocks_merge_ready() {
    let contract = contract("");
    let mut stale_review = report(vec![]);
    attached(
        &mut stale_review,
        &contract,
        &ConvergenceInputs {
            final_review_head: Some(&sha('c')),
            ..ConvergenceInputs::default()
        },
    );
    let summary = stale_review.convergence.as_ref().unwrap();
    assert_eq!(summary.decision, ConvergenceDecision::NotReady);
    assert!(!summary.final_review.as_ref().unwrap().matches_head);
    assert!(stale_review
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::REVIEW_HEAD_MISMATCH));

    let head = head();
    let mut report = report(vec![]);
    attached(
        &mut report,
        &contract,
        &ConvergenceInputs {
            final_review_head: Some(&head),
            ..ConvergenceInputs::default()
        },
    );
    let summary = report.convergence.as_ref().unwrap();
    assert_eq!(summary.decision, ConvergenceDecision::MergeReady);
    assert!(summary.final_review.as_ref().unwrap().matches_head);
}

#[test]
fn opendumper_accept_and_reject_cases() {
    let previous_reports: Vec<PreviousReport> = [
        include_str!("fixtures/opendumper/round-1.json"),
        include_str!("fixtures/opendumper/round-2.json"),
        include_str!("fixtures/opendumper/round-3.json"),
    ]
    .iter()
    .map(|text| PreviousReport::parse(text).expect("fixture"))
    .collect();
    let contract = contract("");
    let (mut accepted, id) = warning_report();
    let transfers = record(vec![follow_up(&id, "6")], vec![]);
    let head = head();
    attached(
        &mut accepted,
        &contract,
        &ConvergenceInputs {
            previous_reports: &previous_reports,
            record: Some(&transfers),
            final_review_head: Some(&head),
            freeze: None,
        },
    );
    assert_eq!(
        accepted.convergence.as_ref().unwrap().decision,
        ConvergenceDecision::MergeReady
    );

    // Same history, but the final review happened before the current HEAD.
    let (mut rejected, id) = warning_report();
    let transfers = record(vec![follow_up(&id, "6")], vec![]);
    let reviewed = sha('c');
    attached(
        &mut rejected,
        &contract,
        &ConvergenceInputs {
            previous_reports: &previous_reports,
            record: Some(&transfers),
            final_review_head: Some(&reviewed),
            freeze: None,
        },
    );
    let summary = rejected.convergence.as_ref().unwrap();
    assert_eq!(summary.decision, ConvergenceDecision::NotReady);
    assert!(!summary.final_review.as_ref().unwrap().matches_head);
}
