//! Environment-driven configuration with fail-fast validation.
//!
//! Secrets and limits are configured exclusively through environment variables;
//! the server refuses to start with a missing, short or well-known JWT secret.

use std::env;
use std::net::{IpAddr, SocketAddr};

/// Well-known placeholder secrets that must never be accepted in production.
const FORBIDDEN_SECRETS: &[&str] = &[
    "change-me",
    "changeme",
    "change_me",
    "secret",
    "placeholder",
    "example",
    "test",
    "dummy",
    "insecure",
    "your-secret",
    "your_secret",
    "jwt_secret",
    "password",
];

/// Maximum request body sizes (bytes) per endpoint class.
pub const MAX_BODY_JSON: usize = 1024 * 1024; // 1 MiB for user payloads
pub const MAX_BODY_SMALL: usize = 64 * 1024; // 64 KiB elsewhere
pub const MAX_HEADERS_BYTES: usize = 16 * 1024;

#[derive(Clone)]
pub struct Config {
    pub listen_addr: SocketAddr,
    pub database_path: String,
    pub jwt_secret: Vec<u8>,
    pub token_ttl_seconds: i64,
    pub cors_allowed_origins: Vec<String>,
    pub trusted_proxy: bool,
    pub rate_limit_per_minute: u32,
    pub auth_rate_limit_per_minute: u32,
    pub lockout_threshold: u32,
    pub lockout_seconds: i64,
    pub seed: bool,
    pub static_dir: Option<String>,
    pub worker_threads: usize,
    pub read_pool_size: usize,
    pub connection_limit: usize,
    pub request_timeout_seconds: u64,
}

impl Config {
    /// Reads and validates every setting from the environment.
    pub fn from_env() -> Result<Self, String> {
        Self::from_env_inner()
    }

    /// A Config with safe test defaults; no environment required.
    pub fn for_tests() -> Self {
        Self::test_defaults()
    }

    /// Test defaults with an isolated file-backed database under `dir`, so
    /// parallel integration tests never share state and stale files do not
    /// leak UNIQUE violations between runs.
    pub fn for_tests_in(dir: &std::path::Path, name: &str) -> Self {
        let mut config = Self::test_defaults();
        config.database_path = dir.join(name).display().to_string();
        config
    }

    fn test_defaults() -> Self {
        Config {
            listen_addr: "127.0.0.1:0".parse().unwrap(),
            database_path: ":memory:".into(),
            jwt_secret: "0123456789abcdef0123456789abcdef".as_bytes().to_vec(),
            token_ttl_seconds: 86_400,
            cors_allowed_origins: Vec::new(),
            trusted_proxy: false,
            rate_limit_per_minute: 1_000_000,
            auth_rate_limit_per_minute: 1_000_000,
            lockout_threshold: 1_000_000,
            lockout_seconds: 1,
            seed: false,
            static_dir: None,
            worker_threads: 2,
            read_pool_size: 2,
            connection_limit: 512,
            request_timeout_seconds: 30,
        }
    }

    /// Minimal config for the `--healthcheck` CLI mode: only the listen
    /// address matters (to derive the probe URL); nothing else is read.
    fn healthcheck_defaults() -> Self {
        let mut config = Self::test_defaults();
        config.listen_addr = env_str("LISTEN_ADDR")
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| SocketAddr::from((IpAddr::from([0, 0, 0, 0]), 8080)));
        config
    }

    /// The actual environment reader, split out so tests can validate a
    /// candidate secret without mutating the process environment.
    fn from_env_inner() -> Result<Self, String> {
        // The `--healthcheck` CLI mode (used by the container HEALTHCHECK,
        // which must run without a shell) only needs to know where to probe;
        // it does not require a valid JWT secret or any other config.
        if std::env::args().any(|arg| arg == "--healthcheck") {
            return Ok(Config::healthcheck_defaults());
        }
        let jwt_secret = read_jwt_secret()?;
        Ok(Config {
            listen_addr: env_str("LISTEN_ADDR")
                .and_then(|v| v.parse().ok())
                .unwrap_or_else(|| SocketAddr::from((IpAddr::from([0, 0, 0, 0]), 8080))),
            database_path: env_str("DATABASE_PATH").unwrap_or_else(|| "./realworld.db".into()),
            jwt_secret,
            token_ttl_seconds: env_parse("TOKEN_TTL_SECONDS").unwrap_or(86_400).max(60),
            cors_allowed_origins: env_str("CORS_ALLOWED_ORIGINS")
                .map(|v| {
                    v.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default(),
            trusted_proxy: env_bool("TRUSTED_PROXY").unwrap_or(false),
            rate_limit_per_minute: env_parse("RATE_LIMIT_PER_MINUTE").unwrap_or(120).max(1),
            auth_rate_limit_per_minute: env_parse("RATE_LIMIT_AUTH_PER_MINUTE")
                .unwrap_or(10)
                .max(1),
            lockout_threshold: env_parse("RATE_LIMIT_LOCKOUT_THRESHOLD")
                .unwrap_or(20)
                .max(1),
            lockout_seconds: env_parse("RATE_LIMIT_LOCKOUT_SECONDS")
                .unwrap_or(900)
                .max(1),
            seed: env_bool("REALWORLD_SEED").unwrap_or(false),
            static_dir: env_str("STATIC_DIR").filter(|v| !v.is_empty()),
            worker_threads: env_parse("WORKER_THREADS").unwrap_or(4).clamp(1, 64),
            read_pool_size: env_parse("READ_POOL_SIZE").unwrap_or(2).clamp(1, 16),
            connection_limit: env_parse("CONNECTION_LIMIT")
                .unwrap_or(512)
                .clamp(1, 100_000),
            request_timeout_seconds: env_parse("REQUEST_TIMEOUT_SECONDS").unwrap_or(30).max(1),
        })
    }
}

pub fn read_jwt_secret() -> Result<Vec<u8>, String> {
    let raw = env_str("JWT_SECRET")
        .ok_or("JWT_SECRET is required (generate one with: openssl rand -hex 32)")?;
    validate_jwt_secret(&raw)
}

/// Pure secret validation, unit-testable without touching the environment.
pub fn validate_jwt_secret(raw: &str) -> Result<Vec<u8>, String> {
    if raw.len() < 32 {
        return Err(
            "JWT_SECRET must be at least 32 bytes; generate one with: openssl rand -hex 32".into(),
        );
    }
    let lowered = raw.to_lowercase();
    if FORBIDDEN_SECRETS.iter().any(|bad| lowered.contains(bad)) {
        return Err("JWT_SECRET is a well-known placeholder; generate a random one with: openssl rand -hex 32".into());
    }
    Ok(raw.as_bytes().to_vec())
}

fn env_str(key: &str) -> Option<String> {
    env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn env_parse<T: std::str::FromStr>(key: &str) -> Option<T> {
    env_str(key).and_then(|v| v.trim().parse().ok())
}

fn env_bool(key: &str) -> Option<bool> {
    env_str(key).map(|v| matches!(v.to_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weak_jwt_secret_is_refused() {
        // Each assertion runs in isolation is not possible with env vars in
        // parallel tests; guard with a mutex-free sequential approach by using
        // a dedicated env var name is not available, so test the pure parts.
        assert!(validate_jwt_secret("short").is_err());
        assert!(validate_jwt_secret("change-me-0123456789abcdef").is_err());
        assert!(validate_jwt_secret(&"a".repeat(32)).is_ok());
    }
}
