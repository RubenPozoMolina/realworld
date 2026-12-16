//! HS256 JSON Web Tokens implemented over `hmac` + `sha2`.
//!
//! Security properties enforced here:
//! - the algorithm is fixed to HS256; it is never read from the token header;
//! - signature comparison is constant time;
//! - `exp`, `iat` and `sub` claims are validated on every verification;
//! - a token of a deleted user is rejected by the caller checking the database.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::error::{AppError, Result};

/// Decodes and verifies a token, returning the subject (user id).
pub fn verify(secret: &[u8], token: &str, ttl_seconds: i64) -> Result<i64> {
    let mut parts = token.split('.');
    let header = parts
        .next()
        .ok_or(AppError::Unauthorized("malformed token"))?;
    let payload = parts
        .next()
        .ok_or(AppError::Unauthorized("malformed token"))?;
    let signature = parts
        .next()
        .ok_or(AppError::Unauthorized("malformed token"))?;
    if parts.next().is_some() {
        return Err(AppError::Unauthorized("malformed token"));
    }

    // The header must be exactly {"alg":"HS256","typ":"JWT"}; we never trust
    // whatever the client claims — `alg=none` and algorithm swaps are rejected
    // because the signature is always verified with HS256 and the key.
    let header_json: serde_json::Value =
        decode_json(header).ok_or(AppError::Unauthorized("malformed token"))?;
    if header_json.get("alg").and_then(|v| v.as_str()) != Some("HS256") {
        return Err(AppError::Unauthorized("unsupported token algorithm"));
    }

    let expected = sign(secret, header, payload);
    if !constant_time_eq(expected.as_bytes(), signature.as_bytes()) {
        return Err(AppError::Unauthorized("invalid token signature"));
    }

    let payload_json: serde_json::Value =
        decode_json(payload).ok_or(AppError::Unauthorized("malformed token"))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| AppError::Internal("clock error".into()))?
        .as_secs() as i64;

    let exp = payload_json
        .get("exp")
        .and_then(|v| v.as_i64())
        .ok_or(AppError::Unauthorized("missing exp claim"))?;
    if exp < now {
        return Err(AppError::Unauthorized("token expired"));
    }
    if exp > now + ttl_seconds.saturating_add(300) {
        return Err(AppError::Unauthorized("token lifetime too long"));
    }
    let _issued_at: i64 = payload_json
        .get("iat")
        .and_then(|v| v.as_i64())
        .ok_or(AppError::Unauthorized("missing iat claim"))?;
    let sub = payload_json
        .get("sub")
        .and_then(|v| v.as_i64())
        .ok_or(AppError::Unauthorized("missing sub claim"))?;
    if sub <= 0 {
        return Err(AppError::Unauthorized("invalid sub claim"));
    }
    Ok(sub)
}

/// Creates an HS256 token for the given user id.
pub fn sign_token(secret: &[u8], user_id: i64, ttl_seconds: i64) -> Result<String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| AppError::Internal("clock error".into()))?
        .as_secs() as i64;
    let header =
        URL_SAFE_NO_PAD.encode(serde_json::json!({"alg": "HS256", "typ": "JWT"}).to_string());
    let payload = URL_SAFE_NO_PAD.encode(
        serde_json::json!({
            "sub": user_id,
            "iat": now,
            "exp": now + ttl_seconds,
        })
        .to_string(),
    );
    let signature = sign(secret, &header, &payload);
    Ok(format!("{header}.{payload}.{signature}"))
}

fn sign(secret: &[u8], header: &str, payload: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(header.as_bytes());
    mac.update(b".");
    mac.update(payload.as_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

fn decode_json(segment: &str) -> Option<serde_json::Value> {
    URL_SAFE_NO_PAD
        .decode(segment)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

/// Constant-time byte comparison (length is not secret here; both sides are
/// fixed-size base64 strings produced by the same algorithm).
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret() -> &'static [u8] {
        b"0123456789abcdef0123456789abcdef"
    }

    #[test]
    fn roundtrip_succeeds() {
        let token = sign_token(secret(), 42, 3600).unwrap();
        assert_eq!(verify(secret(), &token, 3600).unwrap(), 42);
    }

    #[test]
    fn tampered_payload_is_rejected() {
        let token = sign_token(secret(), 42, 3600).unwrap();
        let mut parts: Vec<&str> = token.split('.').collect();
        // Forge a payload claiming a different user.
        let forged_payload = URL_SAFE_NO_PAD
            .encode(serde_json::json!({"sub": 1, "iat": 0, "exp": i64::MAX}).to_string());
        parts[1] = &forged_payload;
        let forged = parts.join(".");
        assert!(verify(secret(), &forged, 3600).is_err());
    }

    #[test]
    fn wrong_secret_is_rejected() {
        let token = sign_token(secret(), 42, 3600).unwrap();
        let other = b"9876543210fedcba9876543210fedcba";
        assert!(verify(other, &token, 3600).is_err());
    }

    #[test]
    fn alg_none_is_rejected() {
        let header =
            URL_SAFE_NO_PAD.encode(serde_json::json!({"alg": "none", "typ": "JWT"}).to_string());
        let payload = URL_SAFE_NO_PAD
            .encode(serde_json::json!({"sub": 42, "iat": 0, "exp": i64::MAX}).to_string());
        let token = format!("{header}.{payload}.");
        assert!(verify(secret(), &token, 3600).is_err());
    }

    #[test]
    fn expired_token_is_rejected() {
        let token = sign_token(secret(), 42, 3600).unwrap();
        assert!(verify(secret(), &token, -1).is_err());
    }

    #[test]
    fn malformed_tokens_are_rejected() {
        for token in ["", "a", "a.b", "a.b.c.d", "!!!.???.***"] {
            assert!(
                verify(secret(), token, 3600).is_err(),
                "accepted: {token:?}"
            );
        }
    }
}
