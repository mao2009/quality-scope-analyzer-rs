//! SHA-256 digests used to pin contracts in evidence and approval records.

use sha2::{Digest, Sha256};

/// SHA-256 of `bytes`, formatted as `sha256:<lowercase hex>`.
pub fn sha256_digest(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity("sha256:".len() + digest.len() * 2);
    out.push_str("sha256:");
    for byte in digest {
        use std::fmt::Write as _;
        // Writing to a String cannot fail.
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Whether `value` has the exact shape produced by [`sha256_digest`].
pub fn is_sha256_digest(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64
        && hex
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_is_prefixed_and_deterministic() {
        let a = sha256_digest(b"schema_version = 1\n");
        let b = sha256_digest(b"schema_version = 1\n");
        assert_eq!(a, b);
        assert!(a.starts_with("sha256:"));
        assert_eq!(a.len(), "sha256:".len() + 64);
        assert!(is_sha256_digest(&a));
    }

    #[test]
    fn digest_changes_with_content() {
        assert_ne!(sha256_digest(b"a"), sha256_digest(b"b"));
    }

    #[test]
    fn digest_format_is_strict() {
        assert!(!is_sha256_digest(""));
        assert!(!is_sha256_digest("sha256:"));
        assert!(!is_sha256_digest(&"sha256:".to_string().repeat(2)));
        assert!(!is_sha256_digest(&format!("sha256:{}", "A".repeat(64))));
    }
}
