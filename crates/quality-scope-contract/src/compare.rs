//! Mechanical comparison of a candidate contract against a trusted one.
//!
//! This is deliberately conservative: it only reports changes that can widen
//! what a change is allowed to do, relax a budget, drop a forbidden path, or
//! remove an acceptance/approval requirement. Anything that cannot be judged
//! mechanically is reported for owner review rather than accepted silently.
//! It never treats the candidate contract as the trusted one.

use crate::Contract;

/// One way a candidate contract is weaker than the trusted contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weakening {
    /// Contract field that changed, for example `change.allowed_paths`.
    pub field: &'static str,
    /// Human-readable, deterministic description of the weaker value.
    pub detail: String,
}

impl Weakening {
    fn new(field: &'static str, detail: impl Into<String>) -> Self {
        Self {
            field,
            detail: detail.into(),
        }
    }
}

/// Every mechanically detectable weakening of `trusted` by `candidate`.
///
/// The result is deterministic and empty when the candidate is equal to or
/// strictly stronger than the trusted contract.
pub fn find_weakenings(trusted: &Contract, candidate: &Contract) -> Vec<Weakening> {
    let mut out = Vec::new();

    if candidate.issue.id != trusted.issue.id {
        out.push(Weakening::new(
            "issue.id",
            format!(
                "issue.id changed from {:?} to {:?}",
                trusted.issue.id, candidate.issue.id
            ),
        ));
    }

    // allowed_paths is a union: every added pattern can only widen it.
    for pattern in &candidate.change.allowed_paths {
        if !trusted.change.allowed_paths.contains(pattern) {
            out.push(Weakening::new(
                "change.allowed_paths",
                format!("allowed path pattern {pattern:?} was added"),
            ));
        }
    }

    // forbidden_paths wins over allowed_paths: dropping one widens the scope.
    for pattern in &trusted.change.forbidden_paths {
        if !candidate.change.forbidden_paths.contains(pattern) {
            out.push(Weakening::new(
                "change.forbidden_paths",
                format!("forbidden path pattern {pattern:?} was removed"),
            ));
        }
    }

    if !trusted.change.allow_dependency_manifest_changes
        && candidate.change.allow_dependency_manifest_changes
    {
        out.push(Weakening::new(
            "change.allow_dependency_manifest_changes",
            "dependency manifest changes became allowed without approval",
        ));
    }

    // Removing a manifest pattern means fewer files are treated as manifests.
    for pattern in &trusted.change.dependency_manifests {
        if !candidate.change.dependency_manifests.contains(pattern) {
            out.push(Weakening::new(
                "change.dependency_manifests",
                format!("dependency manifest pattern {pattern:?} was removed"),
            ));
        }
    }

    for (field, trusted_value, candidate_value) in [
        (
            "change.max_changed_files",
            trusted.change.max_changed_files,
            candidate.change.max_changed_files,
        ),
        (
            "change.max_added_lines",
            trusted.change.max_added_lines,
            candidate.change.max_added_lines,
        ),
        (
            "change.max_deleted_lines",
            trusted.change.max_deleted_lines,
            candidate.change.max_deleted_lines,
        ),
    ] {
        if candidate_value > trusted_value {
            out.push(Weakening::new(
                field,
                format!("budget increased from {trusted_value} to {candidate_value}"),
            ));
        }
    }

    // Removing a required check relaxes acceptance.
    for id in &trusted.checks.required {
        if !candidate.checks.required.contains(id) {
            out.push(Weakening::new(
                "checks.required",
                format!("required check {id:?} was removed"),
            ));
        }
    }

    if trusted.convergence.require_approval && !candidate.convergence.require_approval {
        out.push(Weakening::new(
            "convergence.require_approval",
            "approval is no longer required for convergence",
        ));
    }
    if trusted.approval.required && !candidate.approval.required {
        out.push(Weakening::new(
            "approval.required",
            "approval is no longer required",
        ));
    }

    // Freeze: disabling it, widening its exceptions, removing its extra
    // forbidden paths or moving/removing its start revision all relax it.
    if trusted.freeze.enabled && !candidate.freeze.enabled {
        out.push(Weakening::new(
            "freeze.enabled",
            "the release freeze is no longer enabled",
        ));
    }
    for pattern in &candidate.freeze.allowed_paths {
        if !trusted.freeze.allowed_paths.contains(pattern) {
            out.push(Weakening::new(
                "freeze.allowed_paths",
                format!("freeze exception {pattern:?} was added"),
            ));
        }
    }
    for pattern in &trusted.freeze.forbidden_paths {
        if !candidate.freeze.forbidden_paths.contains(pattern) {
            out.push(Weakening::new(
                "freeze.forbidden_paths",
                format!("freeze forbidden path {pattern:?} was removed"),
            ));
        }
    }
    if trusted.freeze.since.is_some() && candidate.freeze.since != trusted.freeze.since {
        out.push(Weakening::new(
            "freeze.since",
            format!(
                "freeze start changed from {:?} to {:?}",
                trusted.freeze.since, candidate.freeze.since
            ),
        ));
    }

    // `allowed_targets` is a restriction list: an empty list means "any
    // target". Removing the restriction or adding a target widens the policy;
    // a proper subset (or adding a restriction to an empty trusted list) is
    // stricter.
    if !trusted.follow_ups.allowed_targets.is_empty() {
        if candidate.follow_ups.allowed_targets.is_empty() {
            out.push(Weakening::new(
                "follow_ups.allowed_targets",
                "every follow-up target restriction was removed",
            ));
        } else {
            for target in &candidate.follow_ups.allowed_targets {
                if !trusted.follow_ups.allowed_targets.contains(target) {
                    out.push(Weakening::new(
                        "follow_ups.allowed_targets",
                        format!("follow-up target {target:?} was added"),
                    ));
                }
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRUSTED: &str = r#"
schema_version = 1

[issue]
id = "1"

[change]
allowed_paths = ["src/**", "docs/**"]
forbidden_paths = ["src/secret/**", ".github/**"]
allow_dependency_manifest_changes = false
max_changed_files = 5
max_added_lines = 50
max_deleted_lines = 20

[checks]
required = ["fmt", "test"]

[convergence]
require_approval = true

[approval]
required = true
"#;

    fn trusted() -> Contract {
        Contract::parse(TRUSTED).expect("trusted")
    }

    fn fields(candidate: &Contract) -> Vec<&'static str> {
        find_weakenings(&trusted(), candidate)
            .into_iter()
            .map(|w| w.field)
            .collect()
    }

    #[test]
    fn identical_contract_has_no_weakening() {
        assert!(find_weakenings(&trusted(), &trusted()).is_empty());
    }

    #[test]
    fn strict_strengthening_is_not_weakening() {
        let text = TRUSTED
            .replace(
                r#"allowed_paths = ["src/**", "docs/**"]"#,
                r#"allowed_paths = ["src/**"]"#,
            )
            .replace(
                r#"forbidden_paths = ["src/secret/**", ".github/**"]"#,
                r#"forbidden_paths = ["src/secret/**", ".github/**", "docs/internal/**"]"#,
            )
            .replace("max_changed_files = 5", "max_changed_files = 4")
            .replace(
                r#"required = ["fmt", "test"]"#,
                r#"required = ["fmt", "test", "clippy"]"#,
            );
        let stricter = Contract::parse(&text).expect("stricter");
        assert!(find_weakenings(&trusted(), &stricter).is_empty());
    }

    #[test]
    fn widened_allowed_paths_is_detected() {
        let text = TRUSTED.replace(
            r#"allowed_paths = ["src/**", "docs/**"]"#,
            r#"allowed_paths = ["src/**", "docs/**", "scripts/**"]"#,
        );
        let candidate = Contract::parse(&text).unwrap();
        assert_eq!(fields(&candidate), ["change.allowed_paths"]);
    }

    #[test]
    fn removed_forbidden_path_is_detected() {
        let text = TRUSTED.replace(
            r#"forbidden_paths = ["src/secret/**", ".github/**"]"#,
            r#"forbidden_paths = ["src/secret/**"]"#,
        );
        let candidate = Contract::parse(&text).unwrap();
        assert_eq!(fields(&candidate), ["change.forbidden_paths"]);
    }

    #[test]
    fn raised_budgets_are_detected() {
        let text = TRUSTED
            .replace("max_changed_files = 5", "max_changed_files = 6")
            .replace("max_added_lines = 50", "max_added_lines = 500")
            .replace("max_deleted_lines = 20", "max_deleted_lines = 21");
        let candidate = Contract::parse(&text).unwrap();
        assert_eq!(
            fields(&candidate),
            [
                "change.max_changed_files",
                "change.max_added_lines",
                "change.max_deleted_lines"
            ]
        );
    }

    #[test]
    fn lowered_budgets_are_not_weakening() {
        let text = TRUSTED
            .replace("max_changed_files = 5", "max_changed_files = 1")
            .replace("max_added_lines = 50", "max_added_lines = 1")
            .replace("max_deleted_lines = 20", "max_deleted_lines = 1");
        let candidate = Contract::parse(&text).unwrap();
        assert!(find_weakenings(&trusted(), &candidate).is_empty());
    }

    #[test]
    fn manifest_permission_and_pattern_removal_are_detected() {
        let text = TRUSTED
            .replace(
                "allow_dependency_manifest_changes = false",
                "allow_dependency_manifest_changes = true",
            )
            .replace(
                "max_changed_files = 5",
                "dependency_manifests = [\"**/Cargo.toml\"]\nmax_changed_files = 5",
            );
        let candidate = Contract::parse(&text).unwrap();
        let found = fields(&candidate);
        assert!(found.contains(&"change.allow_dependency_manifest_changes"));
        assert!(found.contains(&"change.dependency_manifests"));
    }

    #[test]
    fn removed_check_and_approval_requirements_are_detected() {
        let text = TRUSTED
            .replace(r#"required = ["fmt", "test"]"#, r#"required = ["fmt"]"#)
            .replace("require_approval = true", "require_approval = false")
            .replace("required = true", "required = false");
        let candidate = Contract::parse(&text).unwrap();
        assert_eq!(
            fields(&candidate),
            [
                "checks.required",
                "convergence.require_approval",
                "approval.required"
            ]
        );
    }

    #[test]
    fn issue_target_change_is_detected() {
        let text = TRUSTED.replace(r#"id = "1""#, r#"id = "2""#);
        let candidate = Contract::parse(&text).unwrap();
        assert_eq!(fields(&candidate), ["issue.id"]);
    }

    #[test]
    fn freeze_and_follow_up_relaxations_are_detected() {
        let trusted = Contract::parse(&format!(
            "{TRUSTED}\n[freeze]\nenabled = true\nsince = \"abc\"\nallowed_paths = [\"docs/release/**\"]\nforbidden_paths = [\"src/**\"]\n[follow_ups]\nallowed_targets = [\"6\"]\n"
        ))
        .unwrap();
        let candidate = Contract::parse(&format!(
            "{TRUSTED}\n[freeze]\nenabled = false\nallowed_paths = [\"docs/release/**\", \"src/**\"]\n[follow_ups]\nallowed_targets = [\"6\", \"7\"]\n"
        ))
        .unwrap();
        let fields: Vec<&str> = find_weakenings(&trusted, &candidate)
            .into_iter()
            .map(|w| w.field)
            .collect();
        assert!(fields.contains(&"freeze.enabled"), "{fields:?}");
        assert!(fields.contains(&"freeze.allowed_paths"), "{fields:?}");
        assert!(fields.contains(&"freeze.forbidden_paths"), "{fields:?}");
        assert!(fields.contains(&"freeze.since"), "{fields:?}");
        assert!(fields.contains(&"follow_ups.allowed_targets"), "{fields:?}");
    }

    fn targets_contract(targets: &[&str]) -> Contract {
        let list = targets
            .iter()
            .map(|target| format!("\"{target}\""))
            .collect::<Vec<_>>()
            .join(", ");
        Contract::parse(&format!(
            "{TRUSTED}\n[follow_ups]\nallowed_targets = [{list}]\n"
        ))
        .expect("contract")
    }

    fn weakens_targets(trusted: &[&str], candidate: &[&str]) -> bool {
        find_weakenings(&targets_contract(trusted), &targets_contract(candidate))
            .iter()
            .any(|weakening| weakening.field == "follow_ups.allowed_targets")
    }

    #[test]
    fn allowed_targets_comparison_semantics() {
        // A non-empty list is a restriction; removing it widens the policy.
        assert!(weakens_targets(&["6"], &[]), "non-empty -> empty");
        // Adding a target widens the restriction.
        assert!(weakens_targets(&["6"], &["6", "7"]), "target added");
        // Identical lists are not a weakening.
        assert!(!weakens_targets(&["6"], &["6"]), "identical");
        // A proper subset is stricter.
        assert!(!weakens_targets(&["6", "7"], &["6"]), "proper subset");
        // An empty trusted list means "any"; adding a restriction is stricter.
        assert!(!weakens_targets(&[], &["6"]), "empty -> non-empty");
    }

    #[test]
    fn details_are_deterministic() {
        let text = TRUSTED.replace(
            r#"allowed_paths = ["src/**", "docs/**"]"#,
            r#"allowed_paths = ["src/**", "docs/**", "scripts/**", "tools/**"]"#,
        );
        let candidate = Contract::parse(&text).unwrap();
        let a = find_weakenings(&trusted(), &candidate);
        let b = find_weakenings(&trusted(), &candidate);
        assert_eq!(a, b);
        assert_eq!(a.len(), 2);
    }
}
