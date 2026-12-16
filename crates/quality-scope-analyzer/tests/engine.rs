//! Engine behaviour: scope, budgets, evidence, approval and convergence.

use quality_scope_adapter_git::{ChangeSet, ChangeStatus, ChangedFile};
use quality_scope_analyzer::approval::Approval;
use quality_scope_analyzer::evidence::{CheckEvidence, CheckStatus, Evidence};
use quality_scope_analyzer::{check, converge, rules, Request, State};
use quality_scope_contract::Contract;

const CONTRACT: &str = r#"
schema_version = 1

[issue]
id = "1"

[change]
allowed_paths = ["src/**", "Cargo.toml"]
forbidden_paths = ["src/secret/**"]
max_changed_files = 2
max_added_lines = 10
max_deleted_lines = 5

[checks]
required = ["fmt", "test"]
"#;

fn sha(byte: char) -> String {
    byte.to_string().repeat(40)
}

fn digest() -> String {
    format!("sha256:{}", "a".repeat(64))
}

fn test_contract() -> Contract {
    Contract::parse(CONTRACT).expect("contract")
}

fn file(
    status: ChangeStatus,
    path: &str,
    previous: Option<&str>,
    added: Option<u64>,
    deleted: Option<u64>,
) -> ChangedFile {
    ChangedFile {
        status,
        path: path.to_string(),
        previous_path: previous.map(ToString::to_string),
        added_lines: added,
        deleted_lines: deleted,
    }
}

fn make_changes(files: Vec<ChangedFile>) -> ChangeSet {
    let added = files.iter().filter_map(|f| f.added_lines).sum();
    let deleted = files.iter().filter_map(|f| f.deleted_lines).sum();
    let binary = files
        .iter()
        .filter(|f| f.is_binary())
        .map(|f| f.path.clone())
        .collect();
    ChangeSet {
        base_sha: sha('b'),
        head_sha: sha('h'),
        files,
        added_lines: added,
        deleted_lines: deleted,
        binary_files: binary,
    }
}

fn request<'a>(contract: &'a Contract, changes: &'a ChangeSet) -> Request<'a> {
    Request {
        contract,
        contract_path: "quality-scope.toml".to_string(),
        contract_digest: digest(),
        base_requested: sha('b'),
        head_requested: sha('h'),
        changes,
    }
}

fn evidence(checks: &[(&str, CheckStatus)]) -> Evidence {
    Evidence {
        schema_version: 1,
        head_sha: sha('h'),
        contract_digest: digest(),
        checks: checks
            .iter()
            .map(|(id, status)| CheckEvidence {
                id: (*id).to_string(),
                status: *status,
                command: None,
                details: None,
            })
            .collect(),
    }
}

fn approval(head: &str, contract_digest: &str) -> Approval {
    Approval {
        schema_version: 1,
        head_sha: head.to_string(),
        contract_digest: contract_digest.to_string(),
        approved_by: "owner".to_string(),
        approved_at: None,
        authenticated: true,
    }
}

#[test]
fn allowed_change_passes() {
    let contract = test_contract();
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(0),
    )]);
    let report = check(&request(&contract, &changes));
    assert_eq!(report.summary.state, State::Pass);
    assert_eq!(report.summary.exit_code, 0);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
}

#[test]
fn outside_allowed_is_a_scope_violation() {
    let contract = test_contract();
    let changes = make_changes(vec![file(
        ChangeStatus::Added,
        "docs/readme.md",
        None,
        Some(1),
        Some(0),
    )]);
    let report = check(&request(&contract, &changes));
    assert_eq!(report.summary.state, State::ScopeViolation);
    assert_eq!(report.summary.exit_code, 1);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::SCOPE_OUTSIDE_ALLOWED));
}

#[test]
fn forbidden_path_overrides_allowed_path() {
    let contract = test_contract();
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/secret/key.rs",
        None,
        Some(1),
        Some(0),
    )]);
    let report = check(&request(&contract, &changes));
    assert_eq!(report.summary.state, State::ScopeViolation);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::SCOPE_FORBIDDEN));
    assert!(!report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::SCOPE_OUTSIDE_ALLOWED));
}

#[test]
fn forbidden_deletion_is_detected() {
    let contract = test_contract();
    let changes = make_changes(vec![file(
        ChangeStatus::Deleted,
        "src/secret/old.rs",
        None,
        Some(0),
        Some(3),
    )]);
    let report = check(&request(&contract, &changes));
    assert_eq!(report.summary.state, State::ScopeViolation);
    let diagnostic = report
        .diagnostics
        .iter()
        .find(|d| d.rule_id == rules::SCOPE_FORBIDDEN)
        .expect("forbidden diagnostic");
    assert!(
        diagnostic.message.contains("deleted"),
        "{}",
        diagnostic.message
    );
}

#[test]
fn rename_checks_both_endpoints() {
    let contract = test_contract();

    // Allowed -> outside.
    let changes = make_changes(vec![file(
        ChangeStatus::Renamed,
        "docs/moved.rs",
        Some("src/ok.rs"),
        Some(0),
        Some(0),
    )]);
    let report = check(&request(&contract, &changes));
    assert_eq!(report.summary.state, State::ScopeViolation);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.path.as_deref() == Some("docs/moved.rs")));

    // Outside -> allowed (the source is still part of the change).
    let changes = make_changes(vec![file(
        ChangeStatus::Renamed,
        "src/moved.rs",
        Some("docs/original.rs"),
        Some(0),
        Some(0),
    )]);
    let report = check(&request(&contract, &changes));
    assert_eq!(report.summary.state, State::ScopeViolation);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.path.as_deref() == Some("docs/original.rs")));

    // Allowed -> allowed.
    let changes = make_changes(vec![file(
        ChangeStatus::Renamed,
        "src/new.rs",
        Some("src/old.rs"),
        Some(0),
        Some(0),
    )]);
    let report = check(&request(&contract, &changes));
    assert_eq!(report.summary.state, State::Pass);
}

#[test]
fn budget_boundaries_are_inclusive() {
    let mut contract = test_contract();
    contract.change.max_changed_files = 1;
    contract.change.max_added_lines = 1;
    contract.change.max_deleted_lines = 1;

    let at_limit = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(1),
    )]);
    let report = check(&request(&contract, &at_limit));
    assert_eq!(
        report.summary.state,
        State::Pass,
        "{:?}",
        report.diagnostics
    );

    let over_files = make_changes(vec![
        file(ChangeStatus::Modified, "src/a.rs", None, Some(0), Some(0)),
        file(ChangeStatus::Modified, "src/b.rs", None, Some(0), Some(0)),
    ]);
    let report = check(&request(&contract, &over_files));
    assert_eq!(report.summary.state, State::ApprovalRequired);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::BUDGET_CHANGED_FILES));

    let over_added = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/a.rs",
        None,
        Some(2),
        Some(0),
    )]);
    let report = check(&request(&contract, &over_added));
    assert_eq!(report.summary.state, State::ApprovalRequired);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::BUDGET_ADDED_LINES));

    let over_deleted = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/a.rs",
        None,
        Some(0),
        Some(2),
    )]);
    let report = check(&request(&contract, &over_deleted));
    assert_eq!(report.summary.state, State::ApprovalRequired);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::BUDGET_DELETED_LINES));
}

#[test]
fn manifest_change_requires_approval_unless_permitted() {
    let contract = test_contract();
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "Cargo.toml",
        None,
        Some(1),
        Some(1),
    )]);
    let report = check(&request(&contract, &changes));
    assert_eq!(report.summary.state, State::ApprovalRequired);
    assert_eq!(report.summary.exit_code, 3);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::SCOPE_MANIFEST_CHANGED));

    let mut permitted = test_contract();
    permitted.change.allow_dependency_manifest_changes = true;
    let report = check(&request(&permitted, &changes));
    assert_eq!(report.summary.state, State::Pass);
}

#[test]
fn forbidden_manifest_is_a_scope_violation() {
    let mut contract = test_contract();
    contract
        .change
        .forbidden_paths
        .push("Cargo.toml".to_string());
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "Cargo.toml",
        None,
        Some(1),
        Some(1),
    )]);
    let report = check(&request(&contract, &changes));
    assert_eq!(report.summary.state, State::ScopeViolation);
}

#[test]
fn binary_change_requires_approval() {
    let contract = test_contract();
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/data.bin",
        None,
        None,
        None,
    )]);
    let report = check(&request(&contract, &changes));
    assert_eq!(report.summary.state, State::ApprovalRequired);
    assert_eq!(report.changes.as_ref().unwrap().binary_files, 1);
    assert!(!report.changes.as_ref().unwrap().line_counts_complete);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::SCOPE_BINARY_CHANGED));
}

#[test]
fn missing_required_evidence_is_not_a_pass() {
    let contract = test_contract();
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(0),
    )]);
    // `test` is required but absent.
    let evidence = evidence(&[("fmt", CheckStatus::Pass)]);
    let report = converge(&request(&contract, &changes), Some(&evidence), None);
    assert_eq!(report.summary.state, State::EvidenceMissing);
    assert_eq!(report.summary.exit_code, 1);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::EVIDENCE_MISSING && d.message.contains("test")));

    // No evidence at all: one diagnostic per required check.
    let report = converge(&request(&contract, &changes), None, None);
    assert_eq!(report.summary.state, State::EvidenceMissing);
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|d| d.rule_id == rules::EVIDENCE_MISSING)
            .count(),
        2
    );
}

#[test]
fn stale_evidence_is_not_a_pass() {
    let contract = test_contract();
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(0),
    )]);

    let mut wrong_head = evidence(&[("fmt", CheckStatus::Pass), ("test", CheckStatus::Pass)]);
    wrong_head.head_sha = sha('c');
    let report = converge(&request(&contract, &changes), Some(&wrong_head), None);
    assert_eq!(report.summary.state, State::EvidenceStale);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::EVIDENCE_HEAD_MISMATCH));

    let mut wrong_contract = evidence(&[("fmt", CheckStatus::Pass), ("test", CheckStatus::Pass)]);
    wrong_contract.contract_digest = format!("sha256:{}", "b".repeat(64));
    let report = converge(&request(&contract, &changes), Some(&wrong_contract), None);
    assert_eq!(report.summary.state, State::EvidenceStale);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::EVIDENCE_CONTRACT_MISMATCH));
}

#[test]
fn failed_or_skipped_check_is_acceptance_failed() {
    let contract = test_contract();
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(0),
    )]);
    for status in [CheckStatus::Fail, CheckStatus::Error, CheckStatus::Skipped] {
        let evidence = evidence(&[("fmt", CheckStatus::Pass), ("test", status)]);
        let report = converge(&request(&contract, &changes), Some(&evidence), None);
        assert_eq!(report.summary.state, State::AcceptanceFailed, "{status:?}");
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.rule_id == rules::EVIDENCE_CHECK_FAILED));
    }
}

#[test]
fn convergence_eligible_when_everything_passes() {
    let contract = test_contract();
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(0),
    )]);
    let evidence = evidence(&[("fmt", CheckStatus::Pass), ("test", CheckStatus::Pass)]);
    let report = converge(&request(&contract, &changes), Some(&evidence), None);
    assert_eq!(report.summary.state, State::ConvergenceEligible);
    assert_eq!(report.summary.exit_code, 0);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
}

#[test]
fn contract_required_approval_is_enforced_and_satisfied() {
    let mut contract = test_contract();
    contract.approval.required = true;
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(0),
    )]);
    let evidence = evidence(&[("fmt", CheckStatus::Pass), ("test", CheckStatus::Pass)]);

    let report = converge(&request(&contract, &changes), Some(&evidence), None);
    assert_eq!(report.summary.state, State::ApprovalRequired);
    assert_eq!(report.summary.exit_code, 3);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::APPROVAL_MISSING));

    let record = approval(&sha('h'), &digest());
    let report = converge(
        &request(&contract, &changes),
        Some(&evidence),
        Some(&record),
    );
    assert_eq!(report.summary.state, State::ConvergenceEligible);
    assert_eq!(report.summary.exit_code, 0);
}

#[test]
fn post_approval_head_change_is_not_inherited() {
    let mut contract = test_contract();
    contract.approval.required = true;
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(0),
    )]);
    let evidence = evidence(&[("fmt", CheckStatus::Pass), ("test", CheckStatus::Pass)]);
    let old_approval = approval(&sha('c'), &digest());
    let report = converge(
        &request(&contract, &changes),
        Some(&evidence),
        Some(&old_approval),
    );
    assert_eq!(report.summary.state, State::ApprovalStale);
    assert_eq!(report.summary.exit_code, 3);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::APPROVAL_HEAD_MISMATCH));
}

#[test]
fn approval_for_another_contract_is_not_inherited() {
    let mut contract = test_contract();
    contract.approval.required = true;
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(0),
    )]);
    let evidence = evidence(&[("fmt", CheckStatus::Pass), ("test", CheckStatus::Pass)]);
    let other = approval(&sha('h'), &format!("sha256:{}", "f".repeat(64)));
    let report = converge(&request(&contract, &changes), Some(&evidence), Some(&other));
    assert_eq!(report.summary.state, State::ApprovalStale);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::APPROVAL_CONTRACT_MISMATCH));
}

#[test]
fn output_is_deterministic_and_diagnostics_are_sorted() {
    let contract = test_contract();
    let changes = make_changes(vec![
        file(ChangeStatus::Modified, "docs/b.md", None, Some(20), Some(9)),
        file(
            ChangeStatus::Modified,
            "src/secret/a.rs",
            None,
            Some(5),
            Some(5),
        ),
        file(ChangeStatus::Added, "docs/a.md", None, Some(0), Some(0)),
    ]);
    let report = check(&request(&contract, &changes));
    assert!(report.summary.state == State::ScopeViolation);
    let first = report.render_json();
    let second = report.render_json();
    assert_eq!(first, second);
    let mut keys: Vec<_> = report.diagnostics.iter().map(|d| d.sort_key()).collect();
    let sorted = {
        let mut copy = keys.clone();
        copy.sort();
        copy
    };
    assert_eq!(keys, sorted);
    keys.dedup();
    assert_eq!(keys.len(), report.diagnostics.len());
}

#[test]
fn exit_codes_are_stable() {
    assert_eq!(State::Pass.exit_code(), 0);
    assert_eq!(State::ConvergenceEligible.exit_code(), 0);
    assert_eq!(State::ApprovalSatisfied.exit_code(), 0);
    for state in [
        State::ScopeViolation,
        State::EvidenceMissing,
        State::EvidenceStale,
        State::AcceptanceFailed,
    ] {
        assert_eq!(state.exit_code(), 1, "{state:?}");
    }
    assert_eq!(State::InvalidInput.exit_code(), 2);
    for state in [State::ApprovalRequired, State::ApprovalStale] {
        assert_eq!(state.exit_code(), 3, "{state:?}");
    }
}

#[test]
fn matching_approval_resolves_budget_manifest_and_binary_exceptions() {
    let evidence = evidence(&[("fmt", CheckStatus::Pass), ("test", CheckStatus::Pass)]);
    let record = approval(&sha('h'), &digest());

    // Budget exception.
    let mut contract = test_contract();
    contract.change.max_added_lines = 0;
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(0),
    )]);
    let without = converge(&request(&contract, &changes), Some(&evidence), None);
    assert_eq!(without.summary.state, State::ApprovalRequired);
    let with = converge(
        &request(&contract, &changes),
        Some(&evidence),
        Some(&record),
    );
    assert_eq!(with.summary.state, State::ConvergenceEligible);
    assert_eq!(with.summary.exit_code, 0);
    assert!(with
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::BUDGET_ADDED_LINES
            && d.state == State::ApprovalSatisfied
            && d.severity == quality_scope_analyzer::Severity::Info));
    assert!(!with
        .diagnostics
        .iter()
        .any(|d| d.state == State::ApprovalRequired));

    // Dependency-manifest exception.
    let contract = test_contract();
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "Cargo.toml",
        None,
        Some(1),
        Some(1),
    )]);
    let with = converge(
        &request(&contract, &changes),
        Some(&evidence),
        Some(&record),
    );
    assert_eq!(with.summary.state, State::ConvergenceEligible);
    assert!(
        with.diagnostics
            .iter()
            .any(|d| d.rule_id == rules::SCOPE_MANIFEST_CHANGED
                && d.state == State::ApprovalSatisfied)
    );

    // Binary exception.
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/data.bin",
        None,
        None,
        None,
    )]);
    let with = converge(
        &request(&contract, &changes),
        Some(&evidence),
        Some(&record),
    );
    assert_eq!(with.summary.state, State::ConvergenceEligible);
    assert!(with
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::SCOPE_BINARY_CHANGED && d.state == State::ApprovalSatisfied));
}

#[test]
fn stale_approval_does_not_resolve_exceptions() {
    let mut contract = test_contract();
    contract.change.max_added_lines = 0;
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(0),
    )]);
    let evidence = evidence(&[("fmt", CheckStatus::Pass), ("test", CheckStatus::Pass)]);
    let old = approval(&sha('c'), &digest());
    let report = converge(&request(&contract, &changes), Some(&evidence), Some(&old));
    assert_eq!(report.summary.state, State::ApprovalStale);
    assert_eq!(report.summary.exit_code, 3);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::BUDGET_ADDED_LINES && d.state == State::ApprovalRequired));
}

#[test]
fn convergence_require_approval_policy_is_enforced() {
    let mut contract = test_contract();
    contract.convergence.require_approval = true;
    let changes = make_changes(vec![file(
        ChangeStatus::Modified,
        "src/lib.rs",
        None,
        Some(1),
        Some(0),
    )]);
    let evidence = evidence(&[("fmt", CheckStatus::Pass), ("test", CheckStatus::Pass)]);

    let without = converge(&request(&contract, &changes), Some(&evidence), None);
    assert_eq!(without.summary.state, State::ApprovalRequired);
    assert!(without
        .diagnostics
        .iter()
        .any(|d| d.rule_id == rules::APPROVAL_MISSING));

    let record = approval(&sha('h'), &digest());
    let with = converge(
        &request(&contract, &changes),
        Some(&evidence),
        Some(&record),
    );
    assert_eq!(with.summary.state, State::ConvergenceEligible);
}
