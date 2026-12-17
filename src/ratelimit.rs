//! Bounded in-memory rate limiter: token bucket per client address, plus a
//! failed-login counter per account with a temporary lock. All maps are
//! bounded (evicting idle entries) so memory cannot grow without limit.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::Config;
use crate::error::{AppError, Result};

const BUCKET_CLEANUP_SECS: i64 = 600;

#[derive(Default, Clone, Copy)]
struct Bucket {
    tokens: f64,
    last_refill: i64,
}

#[derive(Default)]
struct LoginFailures {
    count: u32,
    locked_until: i64,
}

/// Thread-safe, bounded rate limiter shared by all request handlers.
pub struct RateLimiter {
    per_minute: u32,
    auth_per_minute: u32,
    lockout_threshold: u32,
    lockout_seconds: i64,
    buckets: Mutex<HashMap<String, Bucket>>,
    login_failures: Mutex<HashMap<String, LoginFailures>>,
}

impl RateLimiter {
    pub fn new(config: Config) -> Self {
        RateLimiter {
            per_minute: config.rate_limit_per_minute,
            auth_per_minute: config.auth_rate_limit_per_minute,
            lockout_threshold: config.lockout_threshold,
            lockout_seconds: config.lockout_seconds,
            buckets: Mutex::new(HashMap::new()),
            login_failures: Mutex::new(HashMap::new()),
        }
    }

    /// Consumes one token for the client address; stricter for auth endpoints.
    /// Returns Ok(()) when allowed, Err(TooManyRequests) when the bucket is empty.
    pub fn consume(&self, client: &str, auth_endpoint: bool) -> Result<()> {
        let now = now_micros();
        let limit = if auth_endpoint {
            self.auth_per_minute
        } else {
            self.per_minute
        };
        let limit = limit.max(1) as f64;
        let refill_per_second = limit / 60.0;

        {
            let mut buckets = self
                .buckets
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            self.evict_idle(&mut buckets, now);
            let bucket = buckets.entry(client.to_string()).or_default();
            let elapsed = (now - bucket.last_refill).max(0) as f64 / 1_000_000.0;
            bucket.tokens = (bucket.tokens + elapsed * refill_per_second).min(limit);
            bucket.last_refill = now;
            if bucket.tokens < 1.0 {
                return Err(AppError::TooManyRequests);
            }
            bucket.tokens -= 1.0;
        }
        Ok(())
    }

    /// Registers a failed login for an account; locks it after the threshold.
    /// Returns the number of remaining attempts before the lock engages.
    pub fn register_login_failure(&self, account: &str) -> u32 {
        let now = now_seconds();
        let mut failures = self
            .login_failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if failures.len() > 100_000 {
            failures.retain(|_, entry| entry.locked_until > now);
        }
        let entry = failures.entry(account.to_string()).or_default();
        if entry.locked_until > now {
            return 0;
        }
        entry.count += 1;
        if entry.count >= self.lockout_threshold {
            entry.locked_until = now + self.lockout_seconds;
            entry.count = 0;
            log::warn!("account lockout engaged for {account}");
        }
        entry.count
    }

    /// Clears the failure counter after a successful login.
    pub fn clear_login_failures(&self, account: &str) {
        self.login_failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(account);
    }

    /// True while the account is temporarily locked.
    pub fn account_locked(&self, account: &str) -> bool {
        let now = now_seconds();
        self.login_failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(account)
            .map(|entry| entry.locked_until > now)
            .unwrap_or(false)
    }

    fn evict_idle(&self, buckets: &mut HashMap<String, Bucket>, now: i64) {
        if buckets.len() <= 100_000 {
            return;
        }
        buckets.retain(|_, bucket| now - bucket.last_refill < BUCKET_CLEANUP_SECS * 1_000_000);
    }
}

/// Wall-clock time in microseconds since the epoch. Bucket accounting needs
/// sub-second precision: with whole seconds, a burst within one second would
/// never be rate limited because every request sees elapsed == 0.
fn now_micros() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as i64)
        .unwrap_or(0)
}

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn config() -> Config {
        Config {
            listen_addr: "127.0.0.1:0".parse().unwrap(),
            database_path: ":memory:".into(),
            jwt_secret: b"0123456789abcdef0123456789abcdef".to_vec(),
            token_ttl_seconds: 3600,
            cors_allowed_origins: vec![],
            trusted_proxy: false,
            rate_limit_per_minute: 5,
            auth_rate_limit_per_minute: 2,
            lockout_threshold: 3,
            lockout_seconds: 60,
            seed: false,
            static_dir: None,
            worker_threads: 2,
            read_pool_size: 1,
            connection_limit: 10,
            request_timeout_seconds: 5,
        }
    }

    #[test]
    fn general_bucket_allows_then_blocks() {
        let limiter = RateLimiter::new(config());
        for _ in 0..5 {
            assert!(limiter.consume("1.2.3.4", false).is_ok());
        }
        assert!(matches!(
            limiter.consume("1.2.3.4", false),
            Err(AppError::TooManyRequests)
        ));
        // A different client is unaffected.
        assert!(limiter.consume("5.6.7.8", false).is_ok());
    }

    #[test]
    fn auth_bucket_is_stricter() {
        let limiter = RateLimiter::new(config());
        assert!(limiter.consume("9.9.9.9", true).is_ok());
        assert!(limiter.consume("9.9.9.9", true).is_ok());
        assert!(limiter.consume("9.9.9.9", true).is_err());
    }

    #[test]
    fn account_lockout_after_threshold() {
        let limiter = RateLimiter::new(config());
        assert!(!limiter.account_locked("victim@example.com"));
        limiter.register_login_failure("victim@example.com");
        limiter.register_login_failure("victim@example.com");
        assert!(!limiter.account_locked("victim@example.com"));
        limiter.register_login_failure("victim@example.com");
        assert!(limiter.account_locked("victim@example.com"));
        limiter.clear_login_failures("victim@example.com");
        assert!(!limiter.account_locked("victim@example.com"));
    }
}
