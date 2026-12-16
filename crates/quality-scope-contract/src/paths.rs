//! Repository-relative path handling.
//!
//! All paths are POSIX-style (`/` separated) and relative to the repository
//! root, which is what `git diff -z` reports. Matching is always
//! case-sensitive, even on case-insensitive filesystems, so results do not
//! depend on the host OS.

use glob::{MatchOptions, Pattern};

/// Matching rules shared by every path check.
///
/// - case-sensitive so Windows/macOS and Linux agree;
/// - `*` and `?` never cross `/` (use `**` for a tree);
/// - wildcards may match leading dots (contracts opt in explicitly anyway).
pub const MATCH_OPTIONS: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

/// Validate a contract path pattern.
///
/// Patterns are repository-relative. Absolute paths, backslashes, `.`/`..`
/// components, NUL bytes and trailing slashes are rejected: they are
/// ambiguous across platforms or silently match nothing.
pub fn validate_pattern(pattern: &str) -> Result<(), String> {
    if pattern.is_empty() {
        return Err("pattern must not be empty".to_string());
    }
    if pattern.contains('\0') {
        return Err("pattern must not contain NUL".to_string());
    }
    if pattern.contains('\\') {
        return Err("use '/' as the separator; backslashes are not supported".to_string());
    }
    if pattern.starts_with('/') {
        return Err("pattern must be repository-relative, not absolute".to_string());
    }
    if pattern.ends_with('/') {
        return Err("pattern must not end with '/'; use 'dir/**' to match a tree".to_string());
    }
    for component in pattern.split('/') {
        if component.is_empty() {
            return Err("pattern must not contain empty path components".to_string());
        }
        if component == "." || component == ".." {
            return Err("pattern must not contain '.' or '..' components".to_string());
        }
    }
    Pattern::new(pattern).map_err(|err| err.to_string())?;
    Ok(())
}

/// Whether a repository-relative path reported by Git is acceptable input.
///
/// Git with `-z` reports raw paths relative to the repository root. Anything
/// absolute, backslash-separated or containing `..` cannot be safely matched
/// against the contract and is rejected by the analyzer.
pub fn is_valid_repo_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\0')
        && !path.contains('\\')
        && !path.starts_with('/')
        && !path
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..")
}

/// Match one compiled pattern against a repository-relative path.
pub fn matches(pattern: &str, path: &str) -> bool {
    match Pattern::new(pattern) {
        Ok(pattern) => pattern.matches_with(path, MATCH_OPTIONS),
        // Patterns are validated when the contract is loaded; an invalid
        // pattern can only be a programming error and must not match.
        Err(_) => false,
    }
}

/// Match a path against any pattern in `patterns`.
pub fn matches_any(patterns: &[String], path: &str) -> bool {
    patterns.iter().any(|pattern| matches(pattern, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_star_does_not_cross_separator() {
        assert!(matches("crates/*", "crates/lib.rs"));
        assert!(!matches("crates/*", "crates/a/lib.rs"));
        assert!(matches("crates/**", "crates/a/lib.rs"));
        assert!(matches("crates/**", "crates/lib.rs"));
    }

    #[test]
    fn matching_is_case_sensitive() {
        assert!(matches("src/**", "src/lib.rs"));
        assert!(!matches("src/**", "SRC/lib.rs"));
    }

    #[test]
    fn exact_paths_match_only_themselves() {
        assert!(matches("Cargo.toml", "Cargo.toml"));
        assert!(!matches("Cargo.toml", "crates/x/Cargo.toml"));
    }

    #[test]
    fn invalid_patterns_are_rejected() {
        for pattern in ["", "/abs", "a\\b", "a/../b", "./a", "a//b", "dir/", "["] {
            assert!(validate_pattern(pattern).is_err(), "{pattern:?}");
        }
        for pattern in ["crates/**", "Cargo.toml", "*.rs", "**/Cargo.toml"] {
            assert!(validate_pattern(pattern).is_ok(), "{pattern:?}");
        }
    }

    #[test]
    fn repo_paths_are_validated() {
        assert!(is_valid_repo_path("crates/a/src/lib.rs"));
        assert!(is_valid_repo_path("file with space.rs"));
        assert!(is_valid_repo_path("日本語/ファイル.rs"));
        for path in ["", "/abs", "a\\b", "a/../b", "./a", "a//b"] {
            assert!(!is_valid_repo_path(path), "{path:?}");
        }
    }
}
