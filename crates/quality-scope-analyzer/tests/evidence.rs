//! Evidence and approval record parsing is fail-closed.

use quality_scope_analyzer::approval::{Approval, ApprovalError};
use quality_scope_analyzer::evidence::{is_full_commit_sha, CheckStatus, Evidence, EvidenceError};

const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn digest() -> String {
    format!("sha256:{}", "b".repeat(64))
}

fn evidence_json() -> String {
    format!(
        r#"{{"schema_version":1,"head_sha":"{HEAD}","contract_digest":"{}","checks":[{{"id":"fmt","status":"pass"}},{{"id":"test","status":"skipped"}}]}}"#,
        digest()
    )
}

#[test]
fn valid_evidence_parses() {
    let evidence = Evidence::parse(&evidence_json()).expect("valid");
    assert_eq!(evidence.head_sha, HEAD);
    assert_eq!(evidence.check("test").unwrap().status, CheckStatus::Skipped);
    assert_eq!(evidence.sorted_check_ids(), vec!["fmt", "test"]);
}

#[test]
fn unknown_evidence_field_is_rejected() {
    let json = evidence_json().replace("\"checks\"", "\"approved\":true,\"checks\"");
    assert!(matches!(
        Evidence::parse(&json),
        Err(EvidenceError::Json(_))
    ));
}

#[test]
fn unsupported_evidence_schema_is_rejected() {
    let json = evidence_json().replace("\"schema_version\":1", "\"schema_version\":2");
    assert!(matches!(
        Evidence::parse(&json),
        Err(EvidenceError::UnsupportedSchema { found: 2, .. })
    ));
}

#[test]
fn evidence_head_must_be_a_full_commit_id() {
    for bad in [
        String::new(),
        "abc".to_string(),
        "A".repeat(40),
        "a".repeat(41),
    ] {
        let json = evidence_json().replace(HEAD, &bad);
        assert!(
            matches!(Evidence::parse(&json), Err(EvidenceError::Invalid(_))),
            "{bad}"
        );
    }
    assert!(is_full_commit_sha(HEAD));
    assert!(is_full_commit_sha(&"a".repeat(64)));
}

#[test]
fn evidence_digest_format_is_validated() {
    let json = evidence_json().replace(&digest(), "sha256:short");
    assert!(matches!(
        Evidence::parse(&json),
        Err(EvidenceError::Invalid(_))
    ));
}

#[test]
fn duplicate_evidence_check_ids_are_rejected() {
    let json = evidence_json().replace(
        r#"{"id":"test","status":"skipped"}"#,
        r#"{"id":"fmt","status":"fail"}"#,
    );
    assert!(matches!(
        Evidence::parse(&json),
        Err(EvidenceError::Invalid(_))
    ));
}

#[test]
fn unknown_check_status_is_rejected() {
    let json = evidence_json().replace("\"skipped\"", "\"maybe\"");
    assert!(matches!(
        Evidence::parse(&json),
        Err(EvidenceError::Json(_))
    ));
}

#[test]
fn valid_approval_parses() {
    let json = format!(
        r#"{{"schema_version":1,"head_sha":"{HEAD}","contract_digest":"{}","approved_by":"owner"}}"#,
        digest()
    );
    let approval = Approval::parse(&json).expect("valid");
    assert!(!approval.authenticated);
    assert!(approval.approved_at.is_none());
}

#[test]
fn invalid_approvals_are_rejected() {
    let base = format!(
        r#"{{"schema_version":1,"head_sha":"{HEAD}","contract_digest":"{}","approved_by":"owner"}}"#,
        digest()
    );
    let cases = [
        base.replace("\"schema_version\":1", "\"schema_version\":2"),
        base.replace(HEAD, "abc"),
        base.replace(&digest(), "nope"),
        base.replace("\"owner\"", "\"  \""),
        base.replace(
            "\"approved_by\":\"owner\"",
            "\"approved_by\":\"owner\",\"extra\":1",
        ),
    ];
    for json in cases {
        assert!(Approval::parse(&json).is_err(), "{json}");
    }
    assert!(matches!(
        Approval::parse(&base.replace("\"schema_version\":1", "\"schema_version\":2")),
        Err(ApprovalError::UnsupportedSchema { .. })
    ));
}
