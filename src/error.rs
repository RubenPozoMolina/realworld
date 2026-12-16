//! One error type for the whole application; mapped to the exact RealWorld
//! JSON error shapes at the HTTP boundary. Never exposes internals to clients.

use std::fmt;

use serde_json::{json, Value};

/// Errors raised while handling a request or bootstrapping the application.
#[derive(Debug)]
pub enum AppError {
    /// Field-level validation failures -> 422 `{"errors":{field:[msg]}}`.
    Validation(Vec<(String, String)>),
    /// Missing, invalid or expired token -> 401.
    Unauthorized(&'static str),
    /// Authenticated but not allowed to act on this resource -> 403.
    Forbidden,
    /// Unknown resource -> 404.
    NotFound,
    /// Request body exceeds the configured limit -> 413.
    PayloadTooLarge,
    /// Rate limit exceeded -> 429.
    TooManyRequests,
    /// Anything unexpected; logged server-side, generic message to the client.
    Internal(String),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::Validation(_) => write!(f, "validation failed"),
            AppError::Unauthorized(_) => write!(f, "unauthorized"),
            AppError::Forbidden => write!(f, "forbidden"),
            AppError::NotFound => write!(f, "not found"),
            AppError::PayloadTooLarge => write!(f, "payload too large"),
            AppError::TooManyRequests => write!(f, "too many requests"),
            AppError::Internal(message) => write!(f, "internal error: {message}"),
        }
    }
}

impl std::error::Error for AppError {}

impl AppError {
    /// HTTP status code for this error.
    pub fn status(&self) -> u16 {
        match self {
            AppError::Validation(_) => 422,
            AppError::Unauthorized(_) => 401,
            AppError::Forbidden => 403,
            AppError::NotFound => 404,
            AppError::PayloadTooLarge => 413,
            AppError::TooManyRequests => 429,
            AppError::Internal(_) => 500,
        }
    }

    /// Retry-After header value in seconds, when applicable.
    pub fn retry_after_seconds(&self) -> Option<u64> {
        match self {
            AppError::TooManyRequests => Some(60),
            _ => None,
        }
    }

    /// The exact RealWorld error response body for this error.
    pub fn body(&self) -> Value {
        match self {
            AppError::Validation(fields) => {
                // Group messages per field in declaration order.
                let mut grouped: Vec<(String, Vec<String>)> = Vec::new();
                for (field, message) in fields {
                    if let Some(entry) = grouped.iter_mut().find(|(f, _)| f == field) {
                        entry.1.push(message.clone());
                    } else {
                        grouped.push((field.clone(), vec![message.clone()]));
                    }
                }
                let mut errors = serde_json::Map::new();
                for (field, messages) in grouped {
                    errors.insert(field, json!(messages));
                }
                json!({ "errors": errors })
            }
            AppError::Unauthorized(message) => {
                json!({ "errors": { "email or password is incorrect": [message] } })
            }
            AppError::Forbidden => json!({ "errors": { "body": ["forbidden"] } }),
            AppError::NotFound => json!({ "errors": { "body": ["not found"] } }),
            AppError::PayloadTooLarge => json!({ "errors": { "body": ["payload too large"] } }),
            AppError::TooManyRequests => json!({ "errors": { "body": ["too many requests"] } }),
            AppError::Internal(_) => json!({ "errors": { "body": ["internal error"] } }),
        }
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(error: rusqlite::Error) -> Self {
        match error {
            rusqlite::Error::QueryReturnedNoRows => AppError::NotFound,
            rusqlite::Error::SqliteFailure(ref err, _) => {
                if err.code == rusqlite::ErrorCode::ConstraintViolation {
                    AppError::Validation(vec![("body".into(), "has already been taken".into())])
                } else {
                    log::warn!("sqlite failure: {error}");
                    AppError::Internal("database error".into())
                }
            }
            other => {
                log::warn!("sqlite error: {other}");
                AppError::Internal("database error".into())
            }
        }
    }
}

/// Convenience alias used across handlers.
pub type Result<T> = std::result::Result<T, AppError>;
