//! Profiles: GET profile (optional auth), follow/unfollow (idempotent).

use rusqlite::params;

use crate::api::{authenticate, now_iso8601};
use crate::error::{AppError, Result};
use crate::models::ProfileResponse;
use crate::queryutil::row_to_option;
use crate::server::{ApiResponse, Context};

/// `GET /api/profiles/:username` — authentication optional; the `following`
/// flag is computed for the authenticated caller.
pub fn get(context: &Context) -> Result<ApiResponse> {
    let username = context.param(0).unwrap_or_default().to_lowercase();
    let caller = match context.header("authorization") {
        None => None,
        Some(_) => Some(authenticate(&context.state, context)?),
    };
    let profile = {
        let reader = context.state.db.reader()?;
        row_to_option(reader.query_row(
            "SELECT username, bio, image FROM users WHERE username = ?1",
            params![username],
            |row| {
                Ok(ProfileResponse {
                    username: row.get("username")?,
                    bio: row.get("bio")?,
                    image: row.get("image")?,
                    following: false,
                })
            },
        ))?
    };
    let profile = match profile {
        Some(profile) => profile,
        None => return Err(AppError::NotFound),
    };
    let following = if let Some(caller_id) = caller {
        let target_id: Option<i64> = context
            .state
            .db
            .reader()?
            .query_row(
                "SELECT id FROM users WHERE username = ?1",
                params![profile.username],
                |row| row.get(0),
            )
            .ok();
        match target_id {
            Some(target_id) if target_id != caller_id => {
                let reader = context.state.db.reader()?;
                reader
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM follows WHERE follower_id = ?1 AND followed_id = ?2)",
                        params![caller_id, target_id],
                        |row| row.get::<_, bool>(0),
                    )
                    .map_err(AppError::from)?
            }
            _ => false,
        }
    } else {
        false
    };
    Ok(ApiResponse::json(serde_json::json!({
        "profile": ProfileResponse { following, ..profile }
    })))
}

/// `POST /api/profiles/:username/follow` and DELETE variant. Idempotent;
/// a user cannot follow themselves (422).
pub fn set_follow(context: &Context, follow: bool) -> Result<ApiResponse> {
    let caller_id = authenticate(&context.state, context)?;
    let username = context.param(0).unwrap_or_default().to_lowercase();
    let target_id: Option<i64> = context
        .state
        .db
        .reader()?
        .query_row(
            "SELECT id FROM users WHERE username = ?1",
            params![username],
            |row| row.get(0),
        )
        .ok();
    let Some(target_id) = target_id else {
        return Err(AppError::NotFound);
    };
    if target_id == caller_id {
        return Err(AppError::Validation(vec![(
            "username".to_string(),
            "you cannot follow yourself".to_string(),
        )]));
    }
    {
        let writer = context.state.db.writer()?;
        if follow {
            writer.execute(
                "INSERT OR IGNORE INTO follows (follower_id, followed_id, created_at) VALUES (?1, ?2, ?3)",
                params![caller_id, target_id, now_iso8601()],
            )?;
        } else {
            writer.execute(
                "DELETE FROM follows WHERE follower_id = ?1 AND followed_id = ?2",
                params![caller_id, target_id],
            )?;
        }
    }
    let profile = ProfileResponse {
        username,
        bio: None,
        image: None,
        following: follow,
    };
    // Return the full profile like the spec examples do.
    let full = get(context)?;
    let _ = profile;
    Ok(full)
}
