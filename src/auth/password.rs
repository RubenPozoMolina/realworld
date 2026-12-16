//! Argon2id password hashing with the OWASP minimum parameters.
//!
//! `m=19456 KiB memory (19 MiB)`, `t=2 iterations`, `p=1 lane`, random 16-byte
//! salt per password. Verification is constant time (Argon2 verify compares the
//! derived key in constant time). A dummy hash is used at login time for
//! unknown accounts so that response latency does not reveal account existence.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Algorithm;
use argon2::{Argon2, ParamsBuilder};
use rand_core::OsRng;

use crate::error::{AppError, Result};
use crate::validate;

/// OWASP-recommended minimum Argon2id parameters.
fn argon2_params() -> Argon2<'static> {
    let params = ParamsBuilder::new()
        .m_cost(19_456) // 19 MiB
        .t_cost(2)
        .p_cost(1)
        .output_len(32)
        .build()
        .expect("valid argon2 parameters");
    Argon2::new(Algorithm::Argon2id, argon2::Version::V0x13, params)
}

/// Hashes a plaintext password with a fresh random salt.
pub fn hash(plaintext: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    let hash = argon2_params()
        .hash_password(plaintext.as_bytes(), &salt)
        .map_err(|e| AppError::Internal(format!("password hashing failed: {e}")))?
        .to_string();
    Ok(hash)
}

/// Constant-time verification of a plaintext against a stored hash.
/// An empty stored hash (used for the timing-parity dummy) never matches.
pub fn verify(plaintext: &str, stored_hash: &str) -> bool {
    if stored_hash.is_empty() {
        return false;
    }
    match PasswordHash::new(stored_hash) {
        Ok(parsed) => argon2_params()
            .verify_password(plaintext.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

/// Validates a password for registration/update and returns it normalized.
pub fn validate_password(plaintext: &str) -> Result<String> {
    validate::password(plaintext)
}

/// A hash of a random password, computed once per process; login runs this
/// against it when the account does not exist so that timing parity holds.
pub fn dummy_hash() -> &'static str {
    use std::sync::OnceLock;
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY.get_or_init(|| {
        let salt = SaltString::generate(&mut OsRng);
        argon2_params()
            .hash_password(b"timing-parity-dummy-password", &salt)
            .map(|h| h.to_string())
            .unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify_roundtrip() {
        let hash = hash("correct horse battery staple").unwrap();
        assert!(verify("correct horse battery staple", &hash));
        assert!(!verify("wrong horse battery staple", &hash));
    }

    #[test]
    fn salts_differ_per_password() {
        let a = hash("same password same password").unwrap();
        let b = hash("same password same password").unwrap();
        assert_ne!(a, b);
        assert!(verify("same password same password", &a));
        assert!(verify("same password same password", &b));
    }

    #[test]
    fn verify_rejects_garbage() {
        assert!(!verify("anything", ""));
        assert!(!verify("anything", "not-a-hash"));
    }

    #[test]
    fn password_length_limits() {
        assert!(validate_password("12345678").is_ok());
        assert!(validate_password("1234567").is_err());
        assert!(validate_password(&"a".repeat(128)).is_ok());
        assert!(validate_password(&"a".repeat(129)).is_err());
    }
}
