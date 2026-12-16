//! Comment endpoints: list, create, delete. Only the comment author can delete.

use rusqlite::params;

use crate::api::articles::ExecuteTransaction;
use crate::api::{authenticate, now_iso8601, string_field};
use crate::error::{AppError, Result};
use crate::models::{CommentResponse, ProfileResponse};
use crate::server::{ApiResponse, Context};
use crate::validate;

/// `GET /api/articles/:slug/comments` — ordered by creation (oldest first).
pub fn list(context: &Context) -> Result<ApiResponse> {
    let slug = context.param(0).unwrap_or_default();
    let comments = {
        let reader = context.state.db.reader()?;
        let article_id: Option<i64> = reader
            .query_row(
                "SELECT id FROM articles WHERE slug = ?1",
                params![slug],
                |row| row.get(0),
            )
            .ok();
        let Some(article_id) = article_id else {
            return Err(AppError::NotFound);
        };
        let mut statement = reader.prepare(
            "SELECT c.id, c.body, c.created_at, u.username, u.bio, u.image
             FROM comments c JOIN users u ON u.id = c.author_id
             WHERE c.article_id = ?1
             ORDER BY c.created_at ASC, c.id ASC",
        )?;
        let mut rows = statement.query(params![article_id])?;
        let mut comments = Vec::new();
        while let Some(row) = rows.next()? {
            comments.push(CommentResponse {
                id: row.get("id")?,
                createdAt: row.get("created_at")?,
                updatedAt: row.get("created_at")?,
                body: row.get("body")?,
                author: ProfileResponse {
                    username: row.get("username")?,
                    bio: row.get("bio")?,
                    image: row.get("image")?,
                    following: false,
                },
            });
        }
        comments
    };
    Ok(ApiResponse::json(serde_json::json!({
        "comments": comments
    })))
}

/// `POST /api/articles/:slug/comments` — requires authentication.
pub fn create(context: &Context) -> Result<ApiResponse> {
    let user_id = authenticate(&context.state, context)?;
    let slug = context.param(0).unwrap_or_default();
    let body = context.body.as_ref().ok_or(AppError::NotFound)?;
    let payload = body
        .get("comment")
        .filter(|value| value.is_object())
        .ok_or_else(|| AppError::Validation(vec![("comment".into(), "can't be blank".into())]))?;
    let text = validate::comment(&string_field(payload, "body")?)?;
    let now = now_iso8601();

    let comment_id = {
        let writer = context.state.db.writer()?;
        writer.execute_transaction(|transaction| {
            let article_id: Option<i64> = transaction
                .query_row(
                    "SELECT id FROM articles WHERE slug = ?1",
                    params![slug],
                    |row| row.get(0),
                )
                .ok();
            let Some(article_id) = article_id else {
                return Err(AppError::NotFound);
            };
            transaction.execute(
                "INSERT INTO comments (article_id, author_id, body, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![article_id, user_id, text, now],
            )?;
            Ok::<i64, AppError>(transaction.last_insert_rowid())
        })?
    };

    let reader = context.state.db.reader()?;
    let comment = reader
        .query_row(
            "SELECT c.id, c.body, c.created_at, u.username, u.bio, u.image
             FROM comments c JOIN users u ON u.id = c.author_id
             WHERE c.id = ?1",
            params![comment_id],
            |row| {
                Ok(CommentResponse {
                    id: row.get("id")?,
                    createdAt: row.get("created_at")?,
                    updatedAt: row.get("created_at")?,
                    body: row.get("body")?,
                    author: ProfileResponse {
                        username: row.get("username")?,
                        bio: row.get("bio")?,
                        image: row.get("image")?,
                        following: false,
                    },
                })
            },
        )
        .map_err(AppError::from)?;
    Ok(ApiResponse::json(serde_json::json!({ "comment": comment })))
}

/// `DELETE /api/articles/:slug/comments/:id` — only the comment author.
pub fn delete(context: &Context) -> Result<ApiResponse> {
    let user_id = authenticate(&context.state, context)?;
    let slug = context.param(0).unwrap_or_default();
    let comment_id = context
        .param(1)
        .and_then(|value| value.parse::<i64>().ok())
        .ok_or(AppError::NotFound)?;

    let deleted = {
        let writer = context.state.db.writer()?;
        writer.execute(
            "DELETE FROM comments WHERE id = ?1 AND author_id = ?2
             AND article_id = (SELECT id FROM articles WHERE slug = ?3)",
            params![comment_id, user_id, slug],
        )?
    };
    if deleted == 0 {
        // 403 when the comment exists but belongs to someone else, 404 otherwise.
        let author: Option<i64> = context
            .state
            .db
            .reader()?
            .query_row(
                "SELECT author_id FROM comments WHERE id = ?1",
                params![comment_id],
                |row| row.get(0),
            )
            .ok();
        return match author {
            Some(_) => Err(AppError::Forbidden),
            None => Err(AppError::NotFound),
        };
    }
    Ok(ApiResponse::no_content())
}
