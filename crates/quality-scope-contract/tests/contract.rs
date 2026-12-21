//! Contract parsing/validation tests, with an emphasis on fail-closed input.

use quality_scope_contract::{Contract, ContractError, CONTRACT_SCHEMA_VERSION};

const VALID: &str = r#"
schema_version = 1

[issue]
id = "1"
repository = "mao2009/quality-scope-analyzer-rs"

[change]
allowed_paths = ["crates/**", "Cargo.toml", "Cargo.lock"]
forbidden_paths = [".github/workflows/release.yml"]
allow_dependency_manifest_changes = false
max_changed_files = 10
max_added_lines = 200
max_deleted_lines = 100

[checks]
required = ["fmt", "clippy", "test"]
"#;

fn parse(text: &str) -> Result<Contract, ContractError> {
    Contract::parse(text)
}

#[test]
fn valid_contract_parses_with_defaults() {
    let contract = parse(VALID).expect("valid contract");
    assert_eq!(contract.schema_version, CONTRACT_SCHEMA_VERSION);
    assert_eq!(contract.issue.id, "1");
    assert!(!contract.change.allow_dependency_manifest_changes);
    // Defaults match manifests at any depth, including the repository root.
    assert!(quality_scope_contract::paths::matches_any(
        &contract.change.dependency_manifests,
        "Cargo.toml"
    ));
    assert!(quality_scope_contract::paths::matches_any(
        &contract.change.dependency_manifests,
        "crates/member/Cargo.toml"
    ));
    assert!(!contract.convergence.require_approval);
    assert!(!contract.approval.required);
}

#[test]
fn unknown_top_level_field_is_rejected() {
    let text = format!("{VALID}\nextra = true\n");
    assert!(matches!(parse(&text), Err(ContractError::Toml(_))));
}

#[test]
fn unknown_nested_field_is_rejected() {
    let text = VALID.replace(
        "max_changed_files = 10",
        "max_changed_files = 10\nmax_changed_file = 99",
    );
    assert!(matches!(parse(&text), Err(ContractError::Toml(_))));
}

#[test]
fn unsupported_schema_version_is_rejected() {
    let text = VALID.replace("schema_version = 1", "schema_version = 2");
    assert!(matches!(
        parse(&text),
        Err(ContractError::UnsupportedSchema { found: 2, .. })
    ));
}

#[test]
fn missing_schema_version_is_rejected() {
    let text = VALID.replace("schema_version = 1\n", "");
    assert!(matches!(parse(&text), Err(ContractError::Toml(_))));
}

#[test]
fn empty_allowed_paths_is_rejected() {
    let text = VALID.replace(
        "allowed_paths = [\"crates/**\", \"Cargo.toml\", \"Cargo.lock\"]",
        "allowed_paths = []",
    );
    assert!(matches!(parse(&text), Err(ContractError::Invalid(_))));
}

#[test]
fn invalid_glob_is_rejected() {
    let text = VALID.replace("\"crates/**\"", "\"crates/[\"");
    assert!(matches!(parse(&text), Err(ContractError::Invalid(_))));
}

#[test]
fn absolute_or_backslash_patterns_are_rejected() {
    for bad in ["/abs/**", "crates\\\\**", "crates/../**"] {
        let text = VALID.replace("\"crates/**\"", &format!("\"{bad}\""));
        assert!(
            matches!(parse(&text), Err(ContractError::Invalid(_))),
            "{bad}"
        );
    }
}

#[test]
fn empty_required_checks_is_rejected() {
    let text = VALID.replace(
        "required = [\"fmt\", \"clippy\", \"test\"]",
        "required = []",
    );
    assert!(matches!(parse(&text), Err(ContractError::Invalid(_))));
}

#[test]
fn duplicate_required_checks_are_rejected() {
    let text = VALID.replace(
        "required = [\"fmt\", \"clippy\", \"test\"]",
        "required = [\"test\", \"test\"]",
    );
    assert!(matches!(parse(&text), Err(ContractError::Invalid(_))));
}

#[test]
fn empty_issue_id_is_rejected() {
    let text = VALID.replace("id = \"1\"", "id = \"  \"");
    assert!(matches!(parse(&text), Err(ContractError::Invalid(_))));
}

#[test]
fn missing_budget_is_rejected() {
    let text = VALID.replace("max_added_lines = 200\n", "");
    assert!(matches!(parse(&text), Err(ContractError::Toml(_))));
}

#[test]
fn loaded_contract_digest_covers_raw_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("quality-scope.toml");
    std::fs::write(&path, VALID).unwrap();
    let loaded = Contract::load(&path).expect("load");
    let again = Contract::load(&path).expect("load again");
    assert_eq!(loaded.digest, again.digest);
    assert!(loaded.digest.starts_with("sha256:"));

    // Formatting-only change still changes the pinned digest.
    std::fs::write(&path, format!("{VALID}\n# comment\n")).unwrap();
    let changed = Contract::load(&path).expect("load changed");
    assert_ne!(loaded.digest, changed.digest);
}

#[test]
fn non_utf8_contract_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("quality-scope.toml");
    std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
    assert!(matches!(
        Contract::load(&path),
        Err(ContractError::InvalidEncoding { .. })
    ));
}

#[test]
fn freeze_and_follow_up_policies_parse() {
    let text = format!(
        "{VALID}\n[freeze]\nenabled = true\nsince = \"deadbeef\"\nallowed_paths = [\"docs/release/**\"]\nforbidden_paths = [\"src/**\"]\n[follow_ups]\nallowed_targets = [\"6\", \"7\"]\n"
    );
    let contract = parse(&text).expect("contract with freeze");
    assert!(contract.freeze.enabled);
    assert_eq!(contract.freeze.since.as_deref(), Some("deadbeef"));
    assert_eq!(contract.freeze.allowed_paths, ["docs/release/**"]);
    assert_eq!(contract.follow_ups.allowed_targets, ["6", "7"]);
}

#[test]
fn invalid_freeze_glob_is_rejected() {
    let text = format!("{VALID}\n[freeze]\nenabled = true\nallowed_paths = [\"docs/[\"]\n");
    assert!(matches!(parse(&text), Err(ContractError::Invalid(_))));
}

#[test]
fn empty_follow_up_target_is_rejected() {
    let text = format!("{VALID}\n[follow_ups]\nallowed_targets = [\"\"]\n");
    assert!(matches!(parse(&text), Err(ContractError::Invalid(_))));
}

#[test]
fn unknown_freeze_field_is_rejected() {
    let text = format!("{VALID}\n[freeze]\nenabled = true\nfrozen = true\n");
    assert!(matches!(parse(&text), Err(ContractError::Toml(_))));
}
