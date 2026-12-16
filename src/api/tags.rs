//! Tag endpoint: `GET /api/tags` returns popular tags (most used first).

use rusqlite::params;

use crate::error::Result;

use crate::server::{ApiResponse, Context};

/// `GET /api/tags` — the official RealWorld spec returns a bare array of
/// tag names, so the response body is `["rust", "sqlite", ...]`.
pub fn list(context: &Context) -> Result<ApiResponse> {
    let reader = context.state.db.reader()?;
    let mut statement = reader.prepare(
        "SELECT t.name, COUNT(at.article_id) AS uses
         FROM tags t JOIN article_tags at ON at.tag_id = t.id
         GROUP BY t.id
         ORDER BY uses DESC, t.name ASC
         LIMIT 100",
    )?;
    let mut rows = statement.query(params![])?;
    let mut tags = Vec::new();
    while let Some(row) = rows.next()? {
        tags.push(row.get::<_, String>(0)?);
    }
    Ok(ApiResponse::json(serde_json::Value::Array(
        tags.into_iter().map(serde_json::Value::String).collect(),
    )))
}
