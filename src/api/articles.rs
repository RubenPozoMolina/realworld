//! Article endpoints: list with filters, feed, CRUD by slug.
//!
//! List queries are constant in number regardless of dataset size: the page of
//! rows is fetched first, then authors, tags, favorite counts and the caller's
//! favorited/following flags are loaded for exactly that page's ids.

use rusqlite::params;

use crate::api::{authenticate, now_iso8601, pagination, string_array_field, string_field};
use crate::error::{AppError, Result};
use crate::models::{ArticleResponse, ProfileResponse};
use crate::queryutil::row_to_option;
use crate::server::{ApiResponse, Context};
use crate::slug::base_slug;
use crate::validate;

/// Query filters accepted by GET /api/articles.
struct ArticleFilter {
    tag: Option<String>,
    author: Option<String>,
    favorited_by: Option<String>,
    limit: usize,
    offset: usize,
}

/// `GET /api/articles`
pub fn list(context: &Context) -> Result<ApiResponse> {
    let filter = ArticleFilter {
        tag: context
            .query_param("tag")
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty()),
        author: context
            .query_param("author")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()),
        favorited_by: context.query_param("favorited").and_then(|value| {
            let username = value.trim();
            if username.is_empty() {
                None
            } else {
                Some(username.to_string())
            }
        }),
        limit: 0,
        offset: 0,
    };
    let (limit, offset) = pagination(context);
    let filter = ArticleFilter {
        limit,
        offset,
        ..filter
    };
    let caller = optional_caller(context)?;
    respond_with_list(context, &filter, caller)
}

/// `GET /api/articles/feed` (authenticated): articles from followed users.
pub fn feed(context: &Context) -> Result<ApiResponse> {
    let user_id = authenticate(&context.state, context)?;
    let (limit, offset) = pagination(context);
    let _filter = ArticleFilter {
        tag: None,
        author: None,
        favorited_by: None,
        limit,
        offset,
    };
    let _ = user_id;
    // Feed = articles whose author is followed by the caller. Implemented as a
    // subquery over the follows table: still a fixed number of statements.
    let reader = context.state.db.reader()?;
    let total: i64 = reader.query_row(
        "SELECT COUNT(*) FROM articles
         WHERE author_id IN (SELECT followed_id FROM follows WHERE follower_id = ?1)",
        params![user_id],
        |row| row.get(0),
    )?;
    let mut statement = reader.prepare(
        "SELECT a.id FROM articles a
         WHERE a.author_id IN (SELECT followed_id FROM follows WHERE follower_id = ?1)
         ORDER BY a.created_at DESC, a.id DESC
         LIMIT ?2 OFFSET ?3",
    )?;
    let ids = collect_ids(
        &mut statement,
        params![user_id, limit as i64, offset as i64],
    )?;
    drop(statement);
    drop(reader);
    let articles = hydrate_page(context, &ids, Some(user_id))?;
    Ok(ApiResponse::json(serde_json::json!({
        "articles": articles,
        "articlesCount": total
    })))
}

/// `POST /api/articles`
pub fn create(context: &Context) -> Result<ApiResponse> {
    let user_id = authenticate(&context.state, context)?;
    let body = context.body.as_ref().ok_or(AppError::NotFound)?;
    let payload = parse_new_article(body)?;
    let now = now_iso8601();
    let tags = validate::tags(&payload.tag_list)?;

    let slug = {
        let writer = context.state.db.writer()?;
        let article_id: i64 = writer.execute_transaction(|transaction| {
            let requested = base_slug(&payload.title);
            let slug = reserve_slug(transaction, &requested);
            transaction
                .execute(
                    "INSERT INTO articles (slug, title, description, body, author_id, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                    params![slug, payload.title, payload.description, payload.body, user_id, now],
                )
                .map_err(map_article_violation)?;
            let article_id = transaction.last_insert_rowid();
            set_article_tags(transaction, article_id, &tags)?;
            Ok(article_id)
        })?;
        article_id
    };
    log::debug!("article created by user {user_id}");

    let articles = hydrate_page(context, &[slug], Some(user_id))?;
    respond_single(context, articles.into_iter().next())
}

/// `GET /api/articles/:slug`
pub fn get_one(context: &Context) -> Result<ApiResponse> {
    let slug = context.param(0).unwrap_or_default();
    let caller = optional_caller(context)?;
    let article_id = find_article_id_by_slug(context, slug)?;
    let Some(id) = article_id else {
        return Err(AppError::NotFound);
    };
    let articles = hydrate_page(context, &[id], caller)?;
    respond_single(context, articles.into_iter().next())
}

/// `PUT /api/articles/:slug` — only the author; slug changes with the title.
pub fn update(context: &Context) -> Result<ApiResponse> {
    let user_id = authenticate(&context.state, context)?;
    let slug = context.param(0).unwrap_or_default();
    let body = context.body.as_ref().ok_or(AppError::NotFound)?;
    let payload = parse_update_article(body)?;

    let updated_slug;
    {
        let writer = context.state.db.writer()?;
        updated_slug = writer.execute_transaction(|transaction| {
            let author: Option<i64> = transaction
                .query_row(
                    "SELECT author_id FROM articles WHERE slug = ?1",
                    params![slug],
                    |row| row.get(0),
                )
                .ok();
            let Some(author_id) = author else {
                return Err(AppError::NotFound);
            };
            if author_id != user_id {
                return Err(AppError::Forbidden);
            }
            let title = payload.title.clone().unwrap_or_else(|| slug.to_string());
            let validated_title = validate::title(&title)?;
            // Omitted fields keep their stored values (COALESCE on the row).
            let requested = base_slug(&validated_title);
            // Rename only when the new title implies a different slug, and
            // never onto a slug owned by another article.
            let new_slug = reserve_slug_excluding(transaction, &requested, slug);
            let now = now_iso8601();
            let changed = transaction
                .execute(
                    "UPDATE articles SET title = ?1,
                        description = COALESCE(?2, description),
                        body = COALESCE(?3, body),
                        slug = ?4, updated_at = ?5
                     WHERE slug = ?6 AND author_id = ?7",
                    params![
                        validated_title,
                        payload.description,
                        payload.body,
                        new_slug,
                        now,
                        slug,
                        user_id
                    ],
                )
                .map_err(map_article_violation)?;
            if changed == 0 {
                return Err(AppError::NotFound);
            }
            Ok(new_slug)
        })?;
    }

    let article_id = find_article_id_by_slug(context, &updated_slug)?.ok_or(AppError::NotFound)?;
    let articles = hydrate_page(context, &[article_id], Some(user_id))?;
    respond_single(context, articles.into_iter().next())
}

/// `DELETE /api/articles/:slug` — only the author.
pub fn delete(context: &Context) -> Result<ApiResponse> {
    let user_id = authenticate(&context.state, context)?;
    let slug = context.param(0).unwrap_or_default();
    let deleted = {
        let writer = context.state.db.writer()?;
        writer.execute(
            "DELETE FROM articles WHERE slug = ?1 AND author_id = ?2",
            params![slug, user_id],
        )?
    };
    if deleted == 0 {
        // Distinguish 403 (exists, not yours) from 404 (unknown).
        let author: Option<i64> = context
            .state
            .db
            .reader()?
            .query_row(
                "SELECT author_id FROM articles WHERE slug = ?1",
                params![slug],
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

/// `POST /api/articles/:slug/favorite` and DELETE variant. Idempotent.
pub fn set_favorite(context: &Context, favorite: bool) -> Result<ApiResponse> {
    let user_id = authenticate(&context.state, context)?;
    let slug = context.param(0).unwrap_or_default();
    let article_id = find_article_id_by_slug(context, slug)?.ok_or(AppError::NotFound)?;

    {
        let writer = context.state.db.writer()?;
        if favorite {
            writer.execute(
                "INSERT OR IGNORE INTO favorites (user_id, article_id, created_at) VALUES (?1, ?2, ?3)",
                params![user_id, article_id, now_iso8601()],
            )?;
        } else {
            writer.execute(
                "DELETE FROM favorites WHERE user_id = ?1 AND article_id = ?2",
                params![user_id, article_id],
            )?;
        }
    }
    let articles = hydrate_page(context, &[article_id], Some(user_id))?;
    respond_single(context, articles.into_iter().next())
}

// ---------------------------------------------------------------------------
// Query plumbing: the constant-query-count list path
// ---------------------------------------------------------------------------

/// The caller's user id when a valid token is present; None for anonymous.
/// An invalid token still yields 401 (never silently anonymous).
fn optional_caller(context: &Context) -> Result<Option<i64>> {
    match context.header("authorization") {
        None => Ok(None),
        Some(_) => authenticate(&context.state, context).map(Some),
    }
}

fn respond_with_list(
    context: &Context,
    filter: &ArticleFilter,
    caller: Option<i64>,
) -> Result<ApiResponse> {
    let reader = context.state.db.reader()?;
    let (total, ids) = query_page(&reader, filter)?;
    drop(reader);
    let articles = hydrate_page(context, &ids, caller)?;
    Ok(ApiResponse::json(serde_json::json!({
        "articles": articles,
        "articlesCount": total
    })))
}

fn respond_single(_context: &Context, article: Option<ArticleResponse>) -> Result<ApiResponse> {
    match article {
        Some(article) => Ok(ApiResponse::json(serde_json::json!({ "article": article }))),
        None => Err(AppError::NotFound),
    }
}

/// Runs the count + page queries for the filtered list. Two statements total.
fn query_page(
    reader: &crate::db::ArcMutexGuard<'_, rusqlite::Connection>,
    filter: &ArticleFilter,
) -> Result<(i64, Vec<i64>)> {
    // Build the WHERE clause from a fixed whitelist of conditions only;
    // every value is bound as a parameter, never concatenated.
    let mut conditions: Vec<&str> = Vec::new();
    let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
    if let Some(tag) = &filter.tag {
        conditions.push("a.id IN (SELECT article_id FROM article_tags at JOIN tags t ON t.id = at.tag_id WHERE t.name = ?)");
        values.push(Box::new(tag.clone()));
    }
    if let Some(author) = &filter.author {
        conditions.push("a.author_id = (SELECT id FROM users WHERE username = ?)");
        values.push(Box::new(author.clone()));
    }
    if let Some(favorited_by) = &filter.favorited_by {
        conditions.push("a.id IN (SELECT f.article_id FROM favorites f JOIN users u ON u.id = f.user_id WHERE u.username = ?)");
        values.push(Box::new(favorited_by.clone()));
    }
    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };

    let count_sql = format!("SELECT COUNT(*) FROM articles a {where_clause}");
    let total: i64 = {
        let mut statement = reader.prepare(&count_sql)?;
        let mut rows = statement.query(rusqlite::params_from_iter(
            values.iter().map(|value| value.as_ref()),
        ))?;
        rows.next()?
            .and_then(|row| row.get::<_, Option<i64>>(0).ok())
            .unwrap_or(Some(0))
            .unwrap_or(0)
    };

    let page_sql = format!(
        "SELECT a.id FROM articles a {where_clause} ORDER BY a.created_at DESC, a.id DESC LIMIT ? OFFSET ?"
    );
    let mut params_values: Vec<Box<dyn rusqlite::types::ToSql>> = values;
    params_values.push(Box::new(filter.limit as i64));
    params_values.push(Box::new(filter.offset as i64));
    let ids = {
        let mut statement = reader.prepare(&page_sql)?;
        collect_ids(
            &mut statement,
            rusqlite::params_from_iter(params_values.iter().map(|value| value.as_ref())),
        )?
    };
    Ok((total, ids))
}

fn collect_ids(
    statement: &mut rusqlite::Statement<'_>,
    params: impl rusqlite::Params,
) -> Result<Vec<i64>> {
    let mut rows = statement.query(params)?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        ids.push(row.get(0)?);
    }
    Ok(ids)
}

/// Loads the full article objects for a page of ids with a constant number of
/// queries: authors, tags, favorite counts, caller's favorites and following.
fn hydrate_page(
    context: &Context,
    ids: &[i64],
    caller: Option<i64>,
) -> Result<Vec<ArticleResponse>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let reader = context.state.db.reader()?;
    let id_placeholders = placeholders(ids.len());

    // 1. Articles + authors (single join).
    let sql = format!(
        "SELECT a.id, a.author_id, a.slug, a.title, a.description, a.body, a.created_at, a.updated_at,
                u.username, u.bio, u.image,
                (SELECT COUNT(*) FROM favorites f WHERE f.article_id = a.id) AS favorites_count
         FROM articles a JOIN users u ON u.id = a.author_id
         WHERE a.id IN ({id_placeholders})
         ORDER BY a.created_at DESC, a.id DESC"
    );
    let mut statement = reader.prepare(&sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(
        ids.iter().map(|id| rusqlite::types::Value::Integer(*id)),
    ))?;

    let mut articles: Vec<ArticleResponse> = Vec::new();
    let mut author_ids: Vec<i64> = Vec::new();
    // Maps each requested article id to its index in `articles`. The SQL
    // ORDER BY does not guarantee request order, so all later mapping must
    // go through this lookup rather than positional zipping.
    let mut id_to_index: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    while let Some(row) = rows.next()? {
        let article_id: i64 = row.get("id")?;
        let author_id: i64 = row.get("author_id")?;
        articles.push(ArticleResponse {
            slug: row.get("slug")?,
            title: row.get("title")?,
            description: row.get("description")?,
            body: row.get("body")?,
            tagList: Vec::new(),
            createdAt: row.get("created_at")?,
            updatedAt: row.get("updated_at")?,
            favorited: false,
            favoritesCount: row.get("favorites_count")?,
            author: ProfileResponse {
                username: row.get("username")?,
                bio: row.get("bio")?,
                image: row.get("image")?,
                following: false,
            },
        });
        id_to_index.insert(article_id, articles.len() - 1);
        if !author_ids.contains(&author_id) {
            author_ids.push(author_id);
        }
    }
    drop(rows);
    drop(statement);

    // 2. Tags for the page (one query over the page's article ids).
    let tags_sql = format!(
        "SELECT at.article_id, t.name FROM article_tags at JOIN tags t ON t.id = at.tag_id
         WHERE at.article_id IN ({id_placeholders}) ORDER BY t.name"
    );
    let mut statement = reader.prepare(&tags_sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(
        ids.iter().map(|id| rusqlite::types::Value::Integer(*id)),
    ))?;
    let mut tag_lists: std::collections::HashMap<i64, Vec<String>> =
        std::collections::HashMap::new();
    while let Some(row) = rows.next()? {
        let article_id: i64 = row.get(0)?;
        let tag: String = row.get(1)?;
        tag_lists.entry(article_id).or_default().push(tag);
    }
    drop(rows);
    drop(statement);

    // Map tags back onto articles by their real ids (the SELECT may return
    // rows in a different order than `ids`).
    assign_tags(&mut articles, tag_lists, &id_to_index);

    // 3. Caller's favorites for the page (one query).
    if let Some(caller_id) = caller {
        let favorites_sql = format!(
            "SELECT article_id FROM favorites WHERE user_id = ?1 AND article_id IN ({id_placeholders})"
        );
        let mut statement = reader.prepare(&favorites_sql)?;
        let mut params_values: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Integer(caller_id)];
        params_values.extend(ids.iter().map(|id| rusqlite::types::Value::Integer(*id)));
        let mut rows = statement.query(rusqlite::params_from_iter(params_values.iter()))?;
        let mut favorited: std::collections::HashSet<i64> = std::collections::HashSet::new();
        while let Some(row) = rows.next()? {
            favorited.insert(row.get(0)?);
        }
        drop(rows);
        drop(statement);
        mark_favorited(&mut articles, &favorited, &id_to_index);

        // 4. Following flags for the page's authors (one query).
        let following_sql = format!(
            "SELECT followed_id FROM follows WHERE follower_id = ?1 AND followed_id IN ({id_placeholders})"
        );
        let mut statement = reader.prepare(&following_sql)?;
        let mut params_values: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Integer(caller_id)];
        params_values.extend(
            author_ids
                .iter()
                .map(|id| rusqlite::types::Value::Integer(*id)),
        );
        let mut rows = statement.query(rusqlite::params_from_iter(params_values.iter()))?;
        let mut following: std::collections::HashSet<i64> = std::collections::HashSet::new();
        while let Some(row) = rows.next()? {
            following.insert(row.get(0)?);
        }
        drop(rows);
        drop(statement);
        mark_following(&mut articles, &following, &author_ids);
    }

    Ok(articles)
}

fn assign_tags(
    articles: &mut [ArticleResponse],
    tag_lists: std::collections::HashMap<i64, Vec<String>>,
    id_to_index: &std::collections::HashMap<i64, usize>,
) {
    for (article_id, index) in id_to_index {
        if let Some(article) = articles.get_mut(*index) {
            article.tagList = tag_lists.get(article_id).cloned().unwrap_or_default();
        }
    }
}

fn mark_favorited(
    articles: &mut [ArticleResponse],
    favorited: &std::collections::HashSet<i64>,
    id_to_index: &std::collections::HashMap<i64, usize>,
) {
    for (article_id, index) in id_to_index {
        if let Some(article) = articles.get_mut(*index) {
            article.favorited = favorited.contains(article_id);
        }
    }
}

fn mark_following(
    articles: &mut [ArticleResponse],
    following: &std::collections::HashSet<i64>,
    author_ids: &[i64],
) {
    // Build the username -> author-id map while walking the articles:
    // author_ids preserves first-appearance order, which matches the order
    // in which usernames first appear in `articles`.
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut map: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    for article in articles.iter() {
        if seen.insert(article.author.username.clone()) {
            if let Some(id) = author_ids.get(map.len()) {
                map.insert(article.author.username.clone(), *id);
            }
        }
    }
    for article in articles.iter_mut() {
        article.author.following = map
            .get(&article.author.username)
            .map(|id| following.contains(id))
            .unwrap_or(false);
    }
}

fn placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// Runs a closure inside an explicit SQLite transaction on the writer
/// connection. rusqlite 0.31 requires `&mut Connection` for checked
/// transactions; the single-writer topology guarantees exclusive access, so
/// we use `unchecked_transaction` behind the writer mutex.
/// Runs a closure inside an explicit SQLite transaction. Defined here and
/// re-exported through `crate::api`.
pub trait ExecuteTransaction {
    fn execute_transaction<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&rusqlite::Transaction<'_>) -> Result<T>;
}

impl ExecuteTransaction for rusqlite::Connection {
    fn execute_transaction<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&rusqlite::Transaction<'_>) -> Result<T>,
    {
        let transaction = self.unchecked_transaction().map_err(AppError::from)?;
        let result = f(&transaction)?;
        transaction.commit().map_err(AppError::from)?;
        Ok(result)
    }
}

fn find_article_id_by_slug(context: &Context, slug: &str) -> Result<Option<i64>> {
    let reader = context.state.db.reader()?;
    row_to_option(reader.query_row(
        "SELECT id FROM articles WHERE slug = ?1",
        params![slug],
        |row| row.get(0),
    ))
}

/// Sets the tags of an article: inserts missing tag rows and rewrites the
/// article_tags mapping inside the caller's transaction.
fn set_article_tags(
    transaction: &rusqlite::Transaction<'_>,
    article_id: i64,
    tags: &[String],
) -> Result<()> {
    transaction.execute(
        "DELETE FROM article_tags WHERE article_id = ?1",
        params![article_id],
    )?;
    for tag in tags {
        transaction.execute(
            "INSERT OR IGNORE INTO tags (name) VALUES (?1)",
            params![tag],
        )?;
        let tag_id: i64 =
            transaction.query_row("SELECT id FROM tags WHERE name = ?1", params![tag], |row| {
                row.get(0)
            })?;
        transaction.execute(
            "INSERT OR IGNORE INTO article_tags (article_id, tag_id) VALUES (?1, ?2)",
            params![article_id, tag_id],
        )?;
    }
    Ok(())
}

fn parse_new_article(body: &serde_json::Value) -> Result<NewArticlePayloadShape> {
    let payload = body
        .get("article")
        .filter(|value| value.is_object())
        .ok_or_else(|| AppError::Validation(vec![("article".into(), "can't be blank".into())]))?;
    Ok(NewArticlePayloadShape {
        title: validate::title(&string_field(payload, "title")?)?,
        description: validate::description(&string_field(payload, "description")?)?,
        body: validate::body(&string_field(payload, "body")?)?,
        tag_list: string_array_field(payload, "tagList").unwrap_or_default(),
    })
}

/// Local mirror of the request payload after validation.
struct NewArticlePayloadShape {
    title: String,
    description: String,
    body: String,
    tag_list: Vec<String>,
}

struct UpdateArticleShape {
    title: Option<String>,
    description: Option<String>,
    body: Option<String>,
}

fn parse_update_article(body: &serde_json::Value) -> Result<UpdateArticleShape> {
    let payload = body
        .get("article")
        .filter(|value| value.is_object())
        .ok_or_else(|| AppError::Validation(vec![("article".into(), "can't be blank".into())]))?;
    Ok(UpdateArticleShape {
        title: optional_validated(payload, "title", validate::title)?,
        description: optional_validated(payload, "description", validate::description)?,
        body: optional_validated(payload, "body", validate::body)?,
    })
}

/// Validates an optional string field when present.
fn optional_validated(
    payload: &serde_json::Value,
    field: &str,
    validator: fn(&str) -> Result<String>,
) -> Result<Option<String>> {
    match payload.get(field) {
        None => Ok(None),
        Some(value) => {
            let raw = value.as_str().ok_or_else(|| {
                AppError::Validation(vec![(field.to_string(), "can't be blank".to_string())])
            })?;
            validator(raw).map(Some)
        }
    }
}

/// Derives the base slug of an updated article, falling back to the empty
/// string when the title was not changed (the caller keeps the old slug).
#[allow(dead_code)]
fn base_slug_of_title(payload: &UpdateArticleShape) -> String {
    payload.title.as_deref().map(base_slug).unwrap_or_default()
}

/// Maps a UNIQUE violation on article writes to the RealWorld error shape:
/// the slug is derived from the title, so a collision means a sibling article
/// already owns that URL; the client should rename or archive.
fn map_article_violation(error: rusqlite::Error) -> AppError {
    let violation = matches!(
        &error,
        rusqlite::Error::SqliteFailure(inner, _)
            if inner.code == rusqlite::ErrorCode::ConstraintViolation
    );
    if violation {
        AppError::Validation(vec![("slug".into(), "has already been taken".into())])
    } else {
        AppError::from(error)
    }
}

/// Reserves a slug for a write: SQLite compares `UNIQUE` columns
/// case-insensitively by default, and the exact string the UPDATE will store
/// must not collide with another row. Appends a numeric suffix (`-2`, `-3`,
/// ...) while the candidate (case-insensitively) is taken by another article.
fn reserve_slug(transaction: &rusqlite::Connection, requested: &str) -> String {
    reserve_slug_excluding(transaction, requested, "")
}

/// Picks a slug for a write: the requested one when free, otherwise the first
/// free numeric variant. `exclude` is the slug of the row being edited, which
/// must not count as a collision against itself. SQLite's default `UNIQUE`
/// comparison for TEXT is case-insensitive, so the check uses NOCASE too.
fn reserve_slug_excluding(
    transaction: &rusqlite::Connection,
    requested: &str,
    exclude: &str,
) -> String {
    if !slug_taken(transaction, requested, exclude) {
        return requested.to_string();
    }
    let mut suffix = 2u64;
    let mut candidate = format!("{requested}-{suffix}");
    while slug_taken(transaction, &candidate, exclude) {
        suffix += 1;
        candidate = format!("{requested}-{suffix}");
    }
    candidate
}

/// True when some article other than `exclude` already owns this slug.
fn slug_taken(transaction: &rusqlite::Connection, candidate: &str, exclude: &str) -> bool {
    transaction
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM articles WHERE slug = ?1 COLLATE NOCASE AND slug != ?2)",
            params![candidate, exclude],
            |row| row.get::<_, bool>(0),
        )
        .unwrap_or(false)
}
