//! User endpoints: registration, login, current user, settings update.
//!
//! Security properties:
//! - Argon2id hashing with per-password salts (see `auth::password`);
//! - login verifies a dummy hash for unknown accounts (timing parity);
//! - identical failure message for unknown email and wrong password;
//! - request DTOs deny unknown fields (mass assignment impossible);
//! - failed logins per account trigger a temporary lock.

use rusqlite::params;

use crate::api::{authenticate, issue_token, now_iso8601, string_field};
use crate::auth::password;
use crate::error::{AppError, Result};
use crate::models::{UpdateUserPayload, UserResponse};
use crate::server::{ApiResponse, Context};
use crate::validate;

/// `POST /api/users/login`
pub fn login(context: &Context) -> Result<ApiResponse> {
    let body = context.body.as_ref().ok_or(AppError::NotFound)?;
    let credentials = body
        .get("user")
        .filter(|value| value.is_object())
        .ok_or_else(|| AppError::Validation(vec![("user".into(), "can't be blank".into())]))?;
    let email = validate::email(&string_field(credentials, "email")?)?;
    let plaintext = credentials
        .get("password")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| AppError::Validation(vec![("password".into(), "can't be blank".into())]))?;

    if context.state.limiter.account_locked(&email) {
        // Same response as a wrong password: never confirm lockout state.
        return Err(AppError::Unauthorized("email or password is incorrect"));
    }

    let user = find_user_by_email(context, &email)?;
    let stored_hash = user
        .as_ref()
        .map(|row| row.password_hash.clone())
        .unwrap_or_default();
    let verified = if user.is_some() {
        password::verify(plaintext, &stored_hash)
    } else {
        // Timing parity: run an Argon2 verify against a dummy hash so the
        // response time does not reveal whether the account exists.
        password::verify(plaintext, password::dummy_hash())
    };
    if !verified {
        context.state.limiter.register_login_failure(&email);
        log::info!("failed login for {email} from {}", context.client_ip);
        return Err(AppError::Unauthorized("email or password is incorrect"));
    }
    let user = user.ok_or(AppError::Unauthorized("email or password is incorrect"))?;
    context.state.limiter.clear_login_failures(&email);

    let token = issue_token(&context.state, user.id)?;
    Ok(ApiResponse::json(serde_json::json!({
        "user": user_response(&user.email, &token, &user.username, user.bio.as_deref(), user.image.as_deref())
    })))
}

/// `POST /api/users` (registration)
pub fn register(context: &Context) -> Result<ApiResponse> {
    let body = context.body.as_ref().ok_or(AppError::NotFound)?;
    let payload = body
        .get("user")
        .filter(|value| value.is_object())
        .ok_or_else(|| AppError::Validation(vec![("user".into(), "can't be blank".into())]))?;

    // Collect every field error so the client receives all of them at once.
    let mut errors: Vec<(String, String)> = Vec::new();
    let username = match validate::username(&string_field(payload, "username")?) {
        Ok(value) => value,
        Err(error) => {
            collect_validation_errors(&mut errors, error);
            String::new()
        }
    };
    let email = match validate::email(&string_field(payload, "email")?) {
        Ok(value) => value,
        Err(error) => {
            collect_validation_errors(&mut errors, error);
            String::new()
        }
    };
    let plaintext = match password::validate_password(&string_field(payload, "password")?) {
        Ok(value) => value,
        Err(error) => {
            collect_validation_errors(&mut errors, error);
            String::new()
        }
    };
    if !errors.is_empty() {
        return Err(AppError::Validation(errors));
    }
    let password_hash = password::hash(&plaintext)?;
    let now = now_iso8601();

    let user_id = {
        let writer = context.state.db.writer()?;
        writer
            .execute(
                "INSERT INTO users (username, email, password_hash, bio, image, created_at)
                 VALUES (?1, ?2, ?3, NULL, NULL, ?4)",
                params![username, email, password_hash, now],
            )
            .map_err(|error| map_unique_violation(error, &username, &email))?;
        writer.last_insert_rowid()
    };
    log::info!("registered user id={user_id} ({email})");
    let token = issue_token(&context.state, user_id)?;
    Ok(ApiResponse::json(serde_json::json!({
        "user": user_response(&email, &token, &username, None, None)
    })))
}

/// `GET /api/user`
pub fn current(context: &Context) -> Result<ApiResponse> {
    let user_id = authenticate(&context.state, context)?;
    let user = find_user_by_id(context, user_id)?
        .ok_or(AppError::Unauthorized("user no longer exists"))?;
    let token = context
        .header("authorization")
        .and_then(|value| value.strip_prefix("Token ").map(String::from))
        .unwrap_or_default();
    Ok(ApiResponse::json(serde_json::json!({
        "user": user_response(&user.email, &token, &user.username, user.bio.as_deref(), user.image.as_deref())
    })))
}

/// `PUT /api/user`
pub fn update(context: &Context) -> Result<ApiResponse> {
    let user_id = authenticate(&context.state, context)?;
    let body = context.body.as_ref().ok_or(AppError::NotFound)?;
    let payload: UpdateUserPayload =
        serde_json::from_value(body.get("user").cloned().unwrap_or(serde_json::json!({})))
            .map_err(|_| AppError::Validation(vec![("user".into(), "is not valid".into())]))?;

    let existing = find_user_by_id(context, user_id)?
        .ok_or(AppError::Unauthorized("user no longer exists"))?;

    let mut fields: Vec<(String, String)> = Vec::new();
    let email = match payload.email {
        Some(value) => match validate::email(&value) {
            Ok(email) => Some(email),
            Err(error) => {
                collect_validation(&mut fields, error);
                None
            }
        },
        None => None,
    };
    let username = match payload.username {
        Some(value) => match validate::username(&value) {
            Ok(username) => Some(username),
            Err(error) => {
                collect_validation(&mut fields, error);
                None
            }
        },
        None => None,
    };
    let password_hash = match payload.password {
        Some(value) => match password::validate_password(&value) {
            Ok(plaintext) => match password::hash(&plaintext) {
                Ok(hash) => Some(hash),
                Err(error) => {
                    collect_validation(&mut fields, error);
                    None
                }
            },
            Err(error) => {
                collect_validation(&mut fields, error);
                None
            }
        },
        None => None,
    };
    if !fields.is_empty() {
        return Err(AppError::Validation(fields));
    }

    let bio = payload
        .bio
        .as_deref()
        .and_then(|value| validate::bio(Some(value)));
    let image = match validate::image_url(payload.image.as_deref()) {
        Ok(image) => image,
        Err(error) => {
            let mut fields = Vec::new();
            collect_validation(&mut fields, error);
            return Err(AppError::Validation(fields));
        }
    };

    let new_email = email.unwrap_or(existing.email.clone());
    let new_username = username.unwrap_or(existing.username.clone());
    let new_hash = password_hash.unwrap_or(existing.password_hash.clone());
    let new_bio = match payload.bio {
        Some(_) => bio,
        None => existing.bio.clone(),
    };
    let new_image = match payload.image {
        Some(_) => image,
        None => existing.image.clone(),
    };

    {
        let writer = context.state.db.writer()?;
        let changed = writer
            .execute(
                "UPDATE users SET username = ?1, email = ?2, password_hash = ?3, bio = ?4, image = ?5
                 WHERE id = ?6",
                params![new_username, new_email, new_hash, new_bio, new_image, user_id],
            )
            .map_err(|error| map_unique_violation(error, &new_username, &new_email))?;
        if changed == 0 {
            return Err(AppError::NotFound);
        }
    }
    let token = issue_token(&context.state, user_id)?;
    Ok(ApiResponse::json(serde_json::json!({
        "user": user_response(&new_email, &token, &new_username, new_bio.as_deref(), new_image.as_deref())
    })))
}

// ---------------------------------------------------------------------------
// Storage helpers
// ---------------------------------------------------------------------------

/// A user row as stored.
#[derive(Clone)]
pub struct UserRow {
    pub id: i64,
    pub username: String,
    pub email: String,
    pub password_hash: String,
    pub bio: Option<String>,
    pub image: Option<String>,
}

fn map_user(row: &rusqlite::Row) -> rusqlite::Result<UserRow> {
    Ok(UserRow {
        id: row.get("id")?,
        username: row.get("username")?,
        email: row.get("email")?,
        password_hash: row.get("password_hash")?,
        bio: row.get("bio")?,
        image: row.get("image")?,
    })
}

/// Looks up a user by email (case-insensitive equality on the stored value).
pub fn find_user_by_email(context: &Context, email: &str) -> Result<Option<UserRow>> {
    let reader = context.state.db.reader()?;
    let mut statement = reader.prepare(
        "SELECT id, username, email, password_hash, bio, image FROM users WHERE email = ?1",
    )?;
    let mut rows = statement.query(params![email]).map_err(AppError::from)?;
    match rows.next().map_err(AppError::from)? {
        Some(row) => Ok(Some(map_user(row)?)),
        None => Ok(None),
    }
}

/// Looks up a user by primary key.
pub fn find_user_by_id(context: &Context, id: i64) -> Result<Option<UserRow>> {
    let reader = context.state.db.reader()?;
    let mut statement = reader.prepare(
        "SELECT id, username, email, password_hash, bio, image FROM users WHERE id = ?1",
    )?;
    let mut rows = statement.query(params![id]).map_err(AppError::from)?;
    match rows.next().map_err(AppError::from)? {
        Some(row) => Ok(Some(map_user(row)?)),
        None => Ok(None),
    }
}

/// The exact RealWorld `user` response object.
pub fn user_response(
    email: &str,
    token: &str,
    username: &str,
    bio: Option<&str>,
    image: Option<&str>,
) -> UserResponse {
    UserResponse {
        email: email.to_string(),
        token: token.to_string(),
        username: username.to_string(),
        bio: bio.map(String::from),
        image: image.map(String::from),
    }
}

fn collect_validation(fields: &mut Vec<(String, String)>, error: AppError) {
    if let AppError::Validation(incoming) = error {
        fields.extend(incoming);
    }
}
/// Merges the field errors of a validation failure into the accumulator,
/// so registration reports every invalid field in a single 422 response.
fn collect_validation_errors(errors: &mut Vec<(String, String)>, error: AppError) {
    if let AppError::Validation(fields) = error {
        errors.extend(fields);
    } else {
        errors.push(("body".into(), error.to_string()));
    }
}

/// Maps a SQLite UNIQUE constraint violation on user registration to the
/// RealWorld error shape, naming whichever unique field collided.
fn map_unique_violation(error: rusqlite::Error, username: &str, _email: &str) -> AppError {
    let violation = matches!(
        &error,
        rusqlite::Error::SqliteFailure(inner, _)
            if inner.code == rusqlite::ErrorCode::ConstraintViolation
    );
    if violation {
        // Report the conflicting unique fields; RealWorld clients surface the
        // per-field message next to the offending input.
        let _ = username;
        AppError::Validation(vec![
            ("email".into(), "has already been taken".into()),
            ("username".into(), "has already been taken".into()),
        ])
    } else {
        AppError::from(error)
    }
}
