//! Shared request/response models. Request DTOs use `deny_unknown_fields`:
//! mass assignment is structurally impossible because server-owned fields
//! (id, slug, timestamps, counters, author) have no request-side counterpart.
//!
//! The wire format is camelCase (RealWorld spec), so a few Rust field names
//! intentionally differ from snake_case.

#![allow(non_snake_case)]

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    pub user: UserCredentials,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserCredentials {
    pub email: String,
    pub password: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewUserRequest {
    pub user: NewUserPayload,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewUserPayload {
    pub username: String,
    pub email: String,
    pub password: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateUserRequest {
    pub user: UpdateUserPayload,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct UpdateUserPayload {
    pub email: Option<String>,
    pub token: Option<String>,
    pub username: Option<String>,
    pub bio: Option<String>,
    pub image: Option<String>,
    pub password: Option<String>,
}

/// The exact RealWorld `user` response object. `bio` and `image` may be null.
#[derive(Serialize)]
pub struct UserResponse {
    pub email: String,
    pub token: String,
    pub username: String,
    pub bio: Option<String>,
    pub image: Option<String>,
}

// ---------------------------------------------------------------------------
// Profiles
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct ProfileResponse {
    pub username: String,
    pub bio: Option<String>,
    pub image: Option<String>,
    pub following: bool,
}

// ---------------------------------------------------------------------------
// Articles
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewArticleRequest {
    pub article: NewArticlePayload,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewArticlePayload {
    pub title: String,
    pub description: String,
    pub body: String,
    #[serde(default)]
    pub tagList: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateArticleRequest {
    pub article: UpdateArticlePayload,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct UpdateArticlePayload {
    pub title: Option<String>,
    pub description: Option<String>,
    pub body: Option<String>,
}

/// The exact RealWorld `article` response object.
#[derive(Serialize)]
pub struct ArticleResponse {
    pub slug: String,
    pub title: String,
    pub description: String,
    pub body: String,
    pub tagList: Vec<String>,
    pub createdAt: String,
    pub updatedAt: String,
    pub favorited: bool,
    pub favoritesCount: i64,
    pub author: ProfileResponse,
}

/// `{"articles": [...], "articlesCount": N}`
#[derive(Serialize)]
pub struct ArticleListResponse {
    pub articles: Vec<ArticleResponse>,
    pub articlesCount: i64,
}

// ---------------------------------------------------------------------------
// Comments
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewCommentRequest {
    pub comment: NewCommentPayload,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewCommentPayload {
    pub body: String,
}

#[derive(Serialize)]
pub struct CommentResponse {
    pub id: i64,
    pub createdAt: String,
    pub updatedAt: String,
    pub body: String,
    pub author: ProfileResponse,
}

#[derive(Serialize)]
pub struct CommentListResponse {
    pub comments: Vec<CommentResponse>,
}

// ---------------------------------------------------------------------------
// Tags
// ---------------------------------------------------------------------------

/// The tags endpoint returns bare tag-name strings: `{"tags": ["rust", ...]}`.
#[derive(Serialize)]
pub struct TagListResponse {
    pub tags: Vec<String>,
}
