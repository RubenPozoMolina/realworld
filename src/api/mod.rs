//! API handlers: users, profiles, articles, comments, tags, health.
//!
//! Every handler is a small function returning `Result<ApiResponse>`; all
//! errors funnel through `AppError` and get the exact RealWorld JSON shape.

pub mod articles;
pub use articles::ExecuteTransaction;
pub mod comments;
pub mod profiles;
pub mod tags;
pub mod users;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::auth::jwt;
use crate::config::Config;
use crate::db::Database;
use crate::error::{AppError, Result};
use crate::ratelimit::RateLimiter;
use crate::server::{ApiResponse, Context};
use crate::validate;

/// Shared state every handler receives.
pub struct AppState {
    pub config: Arc<Config>,
    pub db: Arc<Database>,
    pub limiter: Arc<RateLimiter>,
}

/// `GET /api/health` — container health check target.
pub fn health(_context: &Context) -> Result<ApiResponse> {
    Ok(ApiResponse::json(serde_json::json!({ "status": "ok" })))
}

pub fn list_articles(context: &Context) -> Result<ApiResponse> {
    articles::list(context)
}

pub fn feed(context: &Context) -> Result<ApiResponse> {
    articles::feed(context)
}

pub fn create_article(context: &Context) -> Result<ApiResponse> {
    articles::create(context)
}

pub fn get_article(context: &Context) -> Result<ApiResponse> {
    articles::get_one(context)
}

pub fn update_article(context: &Context) -> Result<ApiResponse> {
    articles::update(context)
}

pub fn delete_article(context: &Context) -> Result<ApiResponse> {
    articles::delete(context)
}

pub fn list_comments(context: &Context) -> Result<ApiResponse> {
    comments::list(context)
}

pub fn create_comment(context: &Context) -> Result<ApiResponse> {
    comments::create(context)
}

pub fn delete_comment(context: &Context) -> Result<ApiResponse> {
    comments::delete(context)
}

pub fn favorite(context: &Context) -> Result<ApiResponse> {
    articles::set_favorite(context, true)
}

pub fn unfavorite(context: &Context) -> Result<ApiResponse> {
    articles::set_favorite(context, false)
}

pub fn tags(context: &Context) -> Result<ApiResponse> {
    tags::list(context)
}

pub fn login(context: &Context) -> Result<ApiResponse> {
    users::login(context)
}

pub fn register(context: &Context) -> Result<ApiResponse> {
    users::register(context)
}

pub fn current_user(context: &Context) -> Result<ApiResponse> {
    users::current(context)
}

pub fn update_user(context: &Context) -> Result<ApiResponse> {
    users::update(context)
}

pub fn get_profile(context: &Context) -> Result<ApiResponse> {
    profiles::get(context)
}

pub fn follow(context: &Context) -> Result<ApiResponse> {
    profiles::set_follow(context, true)
}

pub fn unfollow(context: &Context) -> Result<ApiResponse> {
    profiles::set_follow(context, false)
}

// ---------------------------------------------------------------------------
// Authentication helpers shared by handlers
// ---------------------------------------------------------------------------

/// Extracts and verifies the caller's identity from the `Authorization:
/// Token <jwt>` header. Returns the user id. Missing/invalid tokens are 401.
pub fn authenticate(state: &AppState, context: &Context) -> Result<i64> {
    let header = context
        .header("authorization")
        .ok_or(AppError::Unauthorized("missing token"))?;
    let token = header
        .strip_prefix("Token ")
        .or_else(|| header.strip_prefix("token "))
        .ok_or(AppError::Unauthorized("malformed authorization header"))?;
    let user_id = jwt::verify(
        &state.config.jwt_secret,
        token,
        state.config.token_ttl_seconds,
    )?;
    // A token of a deleted user must be rejected: check existence on every
    // authenticated request (the users table is tiny and indexed by PK).
    let exists: bool = state
        .db
        .reader()?
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id = ?1)",
            rusqlite::params![user_id],
            |row| row.get(0),
        )
        .map_err(AppError::from)?;
    if !exists {
        return Err(AppError::Unauthorized("user no longer exists"));
    }
    Ok(user_id)
}

/// Issues a fresh token for a user id.
pub fn issue_token(state: &AppState, user_id: i64) -> Result<String> {
    jwt::sign_token(
        &state.config.jwt_secret,
        user_id,
        state.config.token_ttl_seconds,
    )
}

/// Current UTC time as ISO 8601 with milliseconds and `Z`.
pub fn now_iso8601() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    iso8601_from_millis(millis)
}

/// Converts epoch milliseconds to `YYYY-MM-DDTHH:MM:SS.mmmZ` (proleptic
/// Gregorian; no external date crate needed).
pub fn iso8601_from_millis(millis: i64) -> String {
    let seconds = millis.div_euclid(1000);
    let ms = millis.rem_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let time_of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = time_of_day / 3600;
    let minute = (time_of_day % 3600) / 60;
    let second = time_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{ms:03}Z")
}

/// Howard Hinnant's civil_from_days: days since 1970-01-01 to (y, m, d).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

// ---------------------------------------------------------------------------
// JSON payload access helpers (validate types, never trust the client)
// ---------------------------------------------------------------------------

/// Fetches a required string field from a JSON object.
pub fn string_field(value: &serde_json::Value, field: &str) -> Result<String> {
    value
        .get(field)
        .and_then(serde_json::Value::as_str)
        .map(String::from)
        .ok_or_else(|| missing_field(field))
}

/// Fetches an optional string field.
pub fn optional_string_field(value: &serde_json::Value, field: &str) -> Option<String> {
    value
        .get(field)
        .and_then(serde_json::Value::as_str)
        .map(String::from)
}

/// Fetches a required array-of-strings field.
pub fn string_array_field(value: &serde_json::Value, field: &str) -> Result<Vec<String>> {
    value
        .get(field)
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| missing_field(field))?
        .iter()
        .map(|item| {
            item.as_str()
                .map(String::from)
                .ok_or_else(|| missing_field(field))
        })
        .collect()
}

fn missing_field(field: &str) -> AppError {
    AppError::Validation(vec![(field.to_string(), "can't be blank".to_string())])
}

/// Validates a pagination pair from the query string.
pub fn pagination(context: &Context) -> (usize, usize) {
    (
        validate::page_limit(context.query_param("limit")),
        validate::page_offset(context.query_param("offset")),
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601_epoch_is_unix_start() {
        assert_eq!(iso8601_from_millis(0), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn iso8601_formats_known_timestamp() {
        // 2023-11-14T22:13:20.000Z
        assert_eq!(
            iso8601_from_millis(1_700_000_000_000),
            "2023-11-14T22:13:20.000Z"
        );
    }

    #[test]
    fn iso8601_leap_day() {
        // 2024-02-29T00:00:00.000Z
        assert_eq!(
            iso8601_from_millis(1_709_164_800_000),
            "2024-02-29T00:00:00.000Z"
        );
    }

    #[test]
    fn iso8601_milliseconds_preserved() {
        assert!(iso8601_from_millis(1_700_000_000_123).ends_with(".123Z"));
    }
}
