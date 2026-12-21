//! End-to-end CLI tests against real temporary Git repositories.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_quality-scope");

struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            dir: tempfile::tempdir().expect("tempdir"),
        };
        fixture.git(&["init", "-q"]);
        fixture.git(&["config", "user.name", "Quality Scope Test"]);
        fixture.git(&["config", "user.email", "quality-scope@example.invalid"]);
        fixture.git(&["config", "core.autocrlf", "false"]);
        fixture.write("src/lib.rs", "fn main() {}\n");
        fixture.write("Cargo.toml", "[package]\nname = \"fixture\"\n");
        fixture
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.path().join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, contents).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(self.path())
            .args(args)
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn write_contract(&self, body: &str) {
        self.write("quality-scope.toml", body);
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .current_dir(self.path())
            .args(args)
            .output()
            .expect("run quality-scope")
    }

    fn run_json(&self, args: &[&str]) -> (i32, Value, String) {
        let mut full: Vec<&str> = args.to_vec();
        full.extend(["--format", "json"]);
        let output = self.run(&full);
        let code = output.status.code().expect("exit code");
        let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
        assert!(
            !stdout.is_empty(),
            "no JSON output; stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let value: Value = serde_json::from_str(&stdout).expect("valid JSON output");
        (code, value, stdout)
    }

    fn digest(&self) -> String {
        let output = self.run(&["contract", "digest"]);
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }

    fn write_evidence(&self, head: &str, digest: &str, checks: &[(&str, &str)]) -> PathBuf {
        let checks: Vec<String> = checks
            .iter()
            .map(|(id, status)| format!(r#"{{"id":"{id}","status":"{status}"}}"#))
            .collect();
        let json = format!(
            r#"{{"schema_version":1,"head_sha":"{head}","contract_digest":"{digest}","checks":[{}]}}"#,
            checks.join(",")
        );
        self.write("evidence.json", &json);
        self.path().join("evidence.json")
    }

    fn write_approval(&self, head: &str, digest: &str) -> PathBuf {
        let json = format!(
            r#"{{"schema_version":1,"head_sha":"{head}","contract_digest":"{digest}","approved_by":"owner","authenticated":false}}"#
        );
        self.write("approval.json", &json);
        self.path().join("approval.json")
    }
}

const CONTRACT: &str = r#"
schema_version = 1

[issue]
id = "1"

[change]
allowed_paths = ["src/**", "Cargo.toml"]
forbidden_paths = ["src/secret/**"]
max_changed_files = 5
max_added_lines = 50
max_deleted_lines = 50

[checks]
required = ["fmt", "test"]
"#;

#[test]
fn check_pass_is_exit_0_and_json_is_deterministic() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() {\n    println!(\"ok\");\n}\n");
    let head = fixture.commit("change");

    let (code, value, first) = fixture.run_json(&["check", "--base", &base, "--head", &head]);
    assert_eq!(code, 0);
    assert_eq!(value["summary"]["state"], "PASS");
    assert_eq!(value["summary"]["exit_code"], 0);
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["changes"]["changed_files"], 1);

    let second = fixture.run(&[
        "check", "--base", &base, "--head", &head, "--format", "json",
    ]);
    assert_eq!(first, String::from_utf8(second.stdout).unwrap());
}

#[test]
fn check_outside_scope_is_exit_1() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    fixture.write("docs/notes.md", "notes\n");
    let head = fixture.commit("docs");

    let (code, value, _) = fixture.run_json(&["check", "--base", &base, "--head", &head]);
    assert_eq!(code, 1);
    assert_eq!(value["summary"]["state"], "SCOPE_VIOLATION");
    let rules: Vec<&str> = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["rule_id"].as_str().unwrap())
        .collect();
    assert!(rules.contains(&"QSA-SCOPE-001"), "{rules:?}");
}

#[test]
fn check_budget_excess_is_exit_3() {
    let fixture = Fixture::new();
    fixture.write_contract(&CONTRACT.replace("max_changed_files = 5", "max_changed_files = 0"));
    let base = fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() { /* changed */ }\n");
    let head = fixture.commit("change");

    let (code, value, _) = fixture.run_json(&["check", "--base", &base, "--head", &head]);
    assert_eq!(code, 3);
    assert_eq!(value["summary"]["state"], "APPROVAL_REQUIRED");
}

#[test]
fn invalid_contract_is_exit_2() {
    let fixture = Fixture::new();
    fixture.write_contract(&CONTRACT.replace("schema_version = 1", "schema_version = 2"));
    let base = fixture.commit("base");
    let head = fixture.commit("head");

    let (code, value, _) = fixture.run_json(&["check", "--base", &base, "--head", &head]);
    assert_eq!(code, 2);
    assert_eq!(value["summary"]["state"], "INVALID_INPUT");
    assert_eq!(value["diagnostics"][0]["rule_id"], "QSA-CONTRACT-002");
}

#[test]
fn git_failure_is_exit_2() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");

    let (code, value, _) = fixture.run_json(&[
        "check",
        "--base",
        &base,
        "--head",
        "0123456789abcdef0123456789abcdef01234567",
    ]);
    assert_eq!(code, 2);
    assert_eq!(value["summary"]["state"], "INVALID_INPUT");
    assert_eq!(value["diagnostics"][0]["rule_id"], "QSA-GIT-002");
}

#[test]
fn rename_escape_is_detected() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    std::fs::create_dir_all(fixture.path().join("src/secret")).unwrap();
    std::fs::rename(
        fixture.path().join("src/lib.rs"),
        fixture.path().join("src/secret/lib.rs"),
    )
    .unwrap();
    let head = fixture.commit("rename into forbidden");

    let (code, value, _) = fixture.run_json(&["check", "--base", &base, "--head", &head]);
    assert_eq!(code, 1);
    assert_eq!(value["summary"]["state"], "SCOPE_VIOLATION");
    let paths: Vec<&str> = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["path"].as_str())
        .collect();
    assert!(paths.contains(&"src/secret/lib.rs"), "{paths:?}");
}

#[test]
fn converge_is_eligible_with_matching_evidence() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() { /* changed */ }\n");
    let head = fixture.commit("change");
    let digest = fixture.digest();
    let evidence = fixture.write_evidence(&head, &digest, &[("fmt", "pass"), ("test", "pass")]);

    let (code, value, _) = fixture.run_json(&[
        "converge",
        "--base",
        &base,
        "--head",
        &head,
        "--evidence",
        evidence.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(value["summary"]["state"], "CONVERGENCE_ELIGIBLE");
}

#[test]
fn converge_with_no_evidence_is_evidence_missing() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    let head = fixture.commit("head");

    let (code, value, _) = fixture.run_json(&["converge", "--base", &base, "--head", &head]);
    assert_eq!(code, 1);
    assert_eq!(value["summary"]["state"], "EVIDENCE_MISSING");
}

#[test]
fn converge_with_stale_evidence_is_not_a_pass() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() { /* changed */ }\n");
    let head = fixture.commit("change");
    let digest = fixture.digest();
    let evidence = fixture.write_evidence(
        &base, // evidence for the base commit, not the candidate
        &digest,
        &[("fmt", "pass"), ("test", "pass")],
    );

    let (code, value, _) = fixture.run_json(&[
        "converge",
        "--base",
        &base,
        "--head",
        &head,
        "--evidence",
        evidence.to_str().unwrap(),
    ]);
    assert_eq!(code, 1);
    assert_eq!(value["summary"]["state"], "EVIDENCE_STALE");
}

#[test]
fn converge_after_approved_head_change_requires_new_approval() {
    let fixture = Fixture::new();
    fixture.write_contract(&format!("{CONTRACT}\n[approval]\nrequired = true\n"));
    let base = fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() { /* first */ }\n");
    let approved_head = fixture.commit("approved");
    let digest = fixture.digest();
    // The HEAD moves after approval.
    fixture.write("src/lib.rs", "fn main() { /* second */ }\n");
    let head = fixture.commit("after approval");
    let approval = fixture.write_approval(&approved_head, &digest);
    let evidence = fixture.write_evidence(&head, &digest, &[("fmt", "pass"), ("test", "pass")]);

    let (code, value, _) = fixture.run_json(&[
        "converge",
        "--base",
        &base,
        "--head",
        &head,
        "--evidence",
        evidence.to_str().unwrap(),
        "--approval",
        approval.to_str().unwrap(),
    ]);
    assert_eq!(code, 3);
    assert_eq!(value["summary"]["state"], "APPROVAL_STALE");
}

#[test]
fn converge_with_consistent_approval_is_eligible() {
    let fixture = Fixture::new();
    fixture.write_contract(&format!("{CONTRACT}\n[approval]\nrequired = true\n"));
    let base = fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() { /* changed */ }\n");
    let head = fixture.commit("change");
    let digest = fixture.digest();
    let evidence = fixture.write_evidence(&head, &digest, &[("fmt", "pass"), ("test", "pass")]);
    let approval = fixture.write_approval(&head, &digest);

    let (code, value, _) = fixture.run_json(&[
        "converge",
        "--base",
        &base,
        "--head",
        &head,
        "--evidence",
        evidence.to_str().unwrap(),
        "--approval",
        approval.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(value["summary"]["state"], "CONVERGENCE_ELIGIBLE");
}

#[test]
fn failed_required_check_is_acceptance_failed() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() { /* changed */ }\n");
    let head = fixture.commit("change");
    let digest = fixture.digest();
    let evidence = fixture.write_evidence(&head, &digest, &[("fmt", "pass"), ("test", "fail")]);

    let (code, value, _) = fixture.run_json(&[
        "converge",
        "--base",
        &base,
        "--head",
        &head,
        "--evidence",
        evidence.to_str().unwrap(),
    ]);
    assert_eq!(code, 1);
    assert_eq!(value["summary"]["state"], "ACCEPTANCE_FAILED");
}

#[test]
fn human_output_contains_rule_and_action() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    fixture.write("docs/notes.md", "notes\n");
    let head = fixture.commit("docs");

    let output = fixture.run(&["check", "--base", &base, "--head", &head]);
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("QSA-SCOPE-001"), "{stdout}");
    assert!(
        stdout.contains("summary: SCOPE_VIOLATION (exit 1)"),
        "{stdout}"
    );
    assert!(stdout.contains("action:"), "{stdout}");
}

#[test]
fn missing_contract_is_exit_2() {
    let fixture = Fixture::new();
    let base = fixture.commit("base");
    let head = fixture.commit("head");

    let (code, value, _) = fixture.run_json(&["check", "--base", &base, "--head", &head]);
    assert_eq!(code, 2);
    assert_eq!(value["summary"]["state"], "INVALID_INPUT");
    assert_eq!(value["diagnostics"][0]["rule_id"], "QSA-CONTRACT-001");
}

#[test]
fn malformed_evidence_is_exit_2() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    let head = fixture.commit("head");
    fixture.write("evidence.json", "{not json");
    let path = fixture.path().join("evidence.json");

    let (code, value, _) = fixture.run_json(&[
        "converge",
        "--base",
        &base,
        "--head",
        &head,
        "--evidence",
        path.to_str().unwrap(),
    ]);
    assert_eq!(code, 2);
    assert_eq!(value["summary"]["state"], "INVALID_INPUT");
    assert_eq!(value["diagnostics"][0]["rule_id"], "QSA-EVIDENCE-004");
}

#[test]
fn malformed_approval_is_exit_2() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    let head = fixture.commit("head");
    fixture.write("approval.json", r#"{"schema_version":1}"#);
    let path = fixture.path().join("approval.json");

    let (code, value, _) = fixture.run_json(&[
        "converge",
        "--base",
        &base,
        "--head",
        &head,
        "--approval",
        path.to_str().unwrap(),
    ]);
    assert_eq!(code, 2);
    assert_eq!(value["summary"]["state"], "INVALID_INPUT");
    assert_eq!(value["diagnostics"][0]["rule_id"], "QSA-APPROVAL-004");
}

#[test]
fn candidate_contract_can_weaken_its_own_policy_without_a_trusted_baseline() {
    // Demonstrates the gap: with only --contract, a candidate's own weakened
    // contract is used as the policy, so an out-of-scope file passes.
    let fixture = Fixture::new();
    fixture.write("trusted.toml", TRUSTED_CONTRACT);
    fixture.write_contract(WEAKENED_CONTRACT);
    fixture.commit("trusted contract at base");
    fixture.write("scripts/tool.sh", "#!/bin/sh\n");
    fixture.commit("candidate change");
    let (code, report, _) = fixture.run_json(&[
        "--contract",
        "quality-scope.toml",
        "check",
        "--base",
        "HEAD~1",
        "--head",
        "HEAD",
    ]);
    assert_eq!(code, 0, "{}", report);
    assert_eq!(report["summary"]["state"], "PASS");
}

#[test]
fn trusted_contract_detects_weakening_and_keeps_the_trusted_scope() {
    let fixture = Fixture::new();
    fixture.write("trusted.toml", TRUSTED_CONTRACT);
    fixture.write_contract(WEAKENED_CONTRACT);
    fixture.commit("trusted contract at base");
    fixture.write("scripts/tool.sh", "#!/bin/sh\n");
    let head = fixture.commit("candidate change");
    let (code, report, _) = fixture.run_json(&[
        "--contract",
        "quality-scope.toml",
        "check",
        "--base",
        "HEAD~1",
        "--head",
        &head,
        "--trusted-contract",
        "trusted.toml",
    ]);
    assert_eq!(code, 1, "{}", report);
    assert_eq!(report["summary"]["state"], "SCOPE_VIOLATION");
    assert_eq!(report["contract"]["path"], "trusted.toml");
    let rules: Vec<&str> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["rule_id"].as_str().unwrap())
        .collect();
    assert!(rules.contains(&"QSA-SCOPE-002"), "{rules:?}");
    assert!(rules.contains(&"QSA-CONTRACT-003"), "{rules:?}");
}

#[test]
fn unchanged_contract_against_trusted_is_not_weakened() {
    let fixture = Fixture::new();
    fixture.write("trusted.toml", TRUSTED_CONTRACT);
    fixture.write_contract(TRUSTED_CONTRACT);
    fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() { println!(\"ok\"); }\n");
    let head = fixture.commit("change");
    let (code, report, _) = fixture.run_json(&[
        "--contract",
        "quality-scope.toml",
        "check",
        "--base",
        "HEAD~1",
        "--head",
        &head,
        "--trusted-contract",
        "trusted.toml",
    ]);
    assert_eq!(code, 0, "{}", report);
    assert_eq!(report["summary"]["state"], "PASS");
}

#[test]
fn unreadable_trusted_contract_is_not_success() {
    let fixture = Fixture::new();
    fixture.write_contract(TRUSTED_CONTRACT);
    fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() {}\n");
    let head = fixture.commit("change");
    let (code, report, _) = fixture.run_json(&[
        "--contract",
        "quality-scope.toml",
        "check",
        "--base",
        "HEAD~1",
        "--head",
        &head,
        "--trusted-contract",
        "missing.toml",
    ]);
    assert_eq!(code, 2, "{}", report);
    assert_eq!(report["summary"]["state"], "INVALID_INPUT");
    assert_eq!(report["diagnostics"][0]["rule_id"], "QSA-CONTRACT-001");
}

const TRUSTED_CONTRACT: &str = r#"
schema_version = 1

[issue]
id = "1"

[change]
allowed_paths = ["src/**", "quality-scope.toml"]
forbidden_paths = ["scripts/**"]
max_changed_files = 2
max_added_lines = 20
max_deleted_lines = 20

[checks]
required = ["test"]
"#;

const WEAKENED_CONTRACT: &str = r#"
schema_version = 1

[issue]
id = "1"

[change]
allowed_paths = ["**"]
forbidden_paths = []
max_changed_files = 100
max_added_lines = 1000
max_deleted_lines = 1000

[checks]
required = ["smoke"]
"#;

#[test]
fn converge_history_transfer_and_post_review_head() {
    let fixture = Fixture::new();
    fixture.write_contract(&format!("{CONTRACT}\n[approval]\nrequired = true\n"));
    let base = fixture.commit("base");
    fixture.write(
        "Cargo.toml",
        "[package]\nname = \"fixture\"\nversion = \"0.2.0\"\n",
    );
    let head = fixture.commit("manifest change");
    let digest = fixture.digest();
    let evidence = fixture.write_evidence(&head, &digest, &[("fmt", "pass"), ("test", "pass")]);
    let approval = fixture.write_approval(&head, &digest);

    let (code, value, _) = fixture.run_json(&[
        "converge",
        "--base",
        &base,
        "--head",
        &head,
        "--evidence",
        evidence.to_str().unwrap(),
        "--approval",
        approval.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    let finding_id = value["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| finding["rule_id"] == "QSA-SCOPE-003")
        .and_then(|finding| finding["id"].as_str())
        .expect("manifest finding")
        .to_string();

    let record = format!(
        r#"{{"schema_version":1,"head_sha":"{head}","contract_digest":"{digest}","follow_ups":[{{"finding_id":"{finding_id}","disposition":"transferred","owner":"owner","reason":"next release","target_issue":"6","head_sha":"{head}","contract_digest":"{digest}"}}]}}"#
    );
    fixture.write("record.json", &record);
    let record_path = fixture.path().join("record.json");

    let (code, value, _) = fixture.run_json(&[
        "converge",
        "--base",
        &base,
        "--head",
        &head,
        "--evidence",
        evidence.to_str().unwrap(),
        "--approval",
        approval.to_str().unwrap(),
        "--convergence-record",
        record_path.to_str().unwrap(),
        "--final-review-head",
        &head,
    ]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["convergence"]["decision"], "MERGE_READY");
    assert_eq!(value["convergence"]["follow_up_transfers"], 1);

    // The final review happened before the current HEAD: re-verification.
    let (code, value, _) = fixture.run_json(&[
        "converge",
        "--base",
        &base,
        "--head",
        &head,
        "--evidence",
        evidence.to_str().unwrap(),
        "--approval",
        approval.to_str().unwrap(),
        "--convergence-record",
        record_path.to_str().unwrap(),
        "--final-review-head",
        &base,
    ]);
    assert_eq!(code, 1);
    assert_eq!(value["summary"]["state"], "EVIDENCE_STALE");
    assert_eq!(value["convergence"]["decision"], "NOT_READY");
}

#[test]
fn freeze_since_rejects_post_freeze_product_change() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() { /* after freeze */ }\n");
    let head = fixture.commit("after freeze");

    let (code, value, _) = fixture.run_json(&[
        "check",
        "--base",
        &base,
        "--head",
        &head,
        "--freeze-since",
        &base,
    ]);
    assert_eq!(code, 1);
    assert_eq!(value["convergence"]["decision"], "NOT_READY");
    assert_eq!(
        value["convergence"]["freeze"]["escapes"][0]["class"],
        "product_code"
    );
    assert!(value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["rule_id"] == "QSA-FREEZE-001"));
}

#[test]
fn contract_freeze_exception_allows_the_path() {
    let fixture = Fixture::new();
    fixture.write_contract(&format!(
        "{CONTRACT}\n[freeze]\nenabled = true\nallowed_paths = [\"src/**\"]\n"
    ));
    let base = fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() { /* frozen but allowed */ }\n");
    let head = fixture.commit("allowed during freeze");

    let (code, value, _) = fixture.run_json(&["check", "--base", &base, "--head", &head]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["convergence"]["decision"], "MERGE_READY");
    assert!(value["convergence"]["freeze"]["escapes"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn invalid_previous_report_is_exit_2() {
    let fixture = Fixture::new();
    fixture.write_contract(CONTRACT);
    let base = fixture.commit("base");
    fixture.write("src/lib.rs", "fn main() { /* change */ }\n");
    let head = fixture.commit("change");
    fixture.write("bad-report.json", "{ not json");
    let bad = fixture.path().join("bad-report.json");

    let (code, value, _) = fixture.run_json(&[
        "converge",
        "--base",
        &base,
        "--head",
        &head,
        "--previous-report",
        bad.to_str().unwrap(),
    ]);
    assert_eq!(code, 2);
    assert!(value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["rule_id"] == "QSA-CONVERGENCE-001"));
}

#[test]
fn cli_freeze_start_cannot_relax_a_trusted_freeze() {
    let fixture = Fixture::new();
    let base = fixture.commit("base");
    let freeze_start = fixture.commit("freeze start");
    fixture.write("src/frozen/file.rs", "frozen\n");
    let forbidden_change = fixture.commit("forbidden change during freeze");
    let head = fixture.commit("head");
    // The trusted contract is an untracked input, so it is not part of the
    // change under test.
    fixture.write(
        "trusted-freeze.toml",
        &format!(
            "{CONTRACT}\n[freeze]\nenabled = true\nsince = \"{freeze_start}\"\nforbidden_paths = [\"src/frozen/**\"]\n"
        ),
    );
    let contract_path = fixture.path().join("trusted-freeze.toml");

    // Passing a descendant commit as the CLI freeze start would skip the
    // forbidden change: that must be rejected, not accepted.
    let (code, value, _) = fixture.run_json(&[
        "--contract",
        contract_path.to_str().unwrap(),
        "check",
        "--base",
        &base,
        "--head",
        &head,
        "--freeze-since",
        &forbidden_change,
    ]);
    assert_eq!(code, 2, "{value}");
    assert!(value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["rule_id"] == "QSA-FREEZE-003"));

    // Exactly the trusted start keeps the trusted freeze period and still
    // detects the forbidden change.
    let (code, value, _) = fixture.run_json(&[
        "--contract",
        contract_path.to_str().unwrap(),
        "check",
        "--base",
        &base,
        "--head",
        &head,
        "--freeze-since",
        &freeze_start,
    ]);
    assert_eq!(code, 1, "{value}");
    assert_eq!(value["convergence"]["decision"], "NOT_READY");
    assert!(value["convergence"]["freeze"]["escapes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|escape| escape["path"] == "src/frozen/file.rs"));

    // Without the CLI option the trusted start is used.
    let (code, value, _) = fixture.run_json(&[
        "--contract",
        contract_path.to_str().unwrap(),
        "check",
        "--base",
        &base,
        "--head",
        &head,
    ]);
    assert_eq!(code, 1, "{value}");
    assert!(value["convergence"]["freeze"]["escapes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|escape| escape["path"] == "src/frozen/file.rs"));

    // Any other commit, including an earlier ancestor, is rejected.
    let tree = fixture.git(&["rev-parse", &format!("{base}^{{tree}}")]);
    let unrelated = fixture.git(&["commit-tree", &tree, "-m", "unrelated"]);
    for start in [&base, &unrelated] {
        let (code, value, _) = fixture.run_json(&[
            "--contract",
            contract_path.to_str().unwrap(),
            "check",
            "--base",
            &base,
            "--head",
            &head,
            "--freeze-since",
            start,
        ]);
        assert_eq!(code, 2, "{value}");
        assert!(value["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["rule_id"] == "QSA-FREEZE-003"));
    }

    // An unresolvable revision is never a pass.
    let (code, _, _) = fixture.run_json(&[
        "--contract",
        contract_path.to_str().unwrap(),
        "check",
        "--base",
        &base,
        "--head",
        &head,
        "--freeze-since",
        "does-not-exist",
    ]);
    assert_eq!(code, 2);
}

#[test]
fn cli_freeze_start_ancestor_cannot_cancel_a_forbidden_change() {
    let fixture = Fixture::new();
    // A: forbidden content X. F (trusted freeze start): Y. H: back to X.
    fixture.write("src/frozen/data.txt", "X\n");
    let a = fixture.commit("A forbidden content X");
    fixture.write("src/frozen/data.txt", "Y\n");
    let f = fixture.commit("F trusted freeze start");
    fixture.write("src/frozen/data.txt", "X\n");
    let h = fixture.commit("H changes back to X");
    fixture.write(
        "trusted-freeze.toml",
        &format!(
            "{CONTRACT}\n[freeze]\nenabled = true\nsince = \"{f}\"\nforbidden_paths = [\"src/frozen/**\"]\n"
        ),
    );
    let contract_path = fixture.path().join("trusted-freeze.toml");

    // `git diff F H` shows the forbidden change, `git diff A H` shows nothing.
    let (code, value, _) = fixture.run_json(&[
        "--contract",
        contract_path.to_str().unwrap(),
        "check",
        "--base",
        &a,
        "--head",
        &h,
        "--freeze-since",
        &a,
    ]);
    assert_eq!(code, 2, "{value}");
    assert!(value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["rule_id"] == "QSA-FREEZE-003"));
}
