//! Seed data: a few users, articles, comments, tags and follows.
//! Only runs when REALWORLD_SEED=true; never creates default credentials
//! unless that environment variable is explicitly set.

use rusqlite::params;

use crate::api::iso8601_from_millis;
use crate::auth::password;
use crate::db::Database;
use crate::error::{AppError, Result};
use crate::slug::base_slug;
use std::sync::Arc;

/// Seeds the database when it contains no users.
pub fn seed_if_empty(db: &Arc<Database>) -> Result<()> {
    let writer = db.writer()?;
    let user_count: i64 = writer.query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))?;
    if user_count > 0 {
        log::info!("seed skipped: database already has users");
        return Ok(());
    }
    seed_data(&writer)?;
    log::info!("seed data created (REALWORLD_SEED=true)");
    Ok(())
}

fn seed_data(writer: &rusqlite::Connection) -> Result<()> {
    writer.execute_batch("BEGIN")?;
    let result = seed_data_inner(writer);
    match result {
        Ok(()) => writer.execute_batch("COMMIT").map_err(AppError::from),
        Err(error) => {
            let _ = writer.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn seed_data_inner(writer: &rusqlite::Connection) -> Result<()> {
    let users = [
        (
            "maria",
            "maria@example.com",
            "password123",
            "Writing about distributed systems.",
        ),
        (
            "john",
            "john@example.com",
            "password123",
            "Occasional blogger.",
        ),
    ];
    let mut user_ids = Vec::new();
    for (username, email, plaintext, bio) in users {
        let hash = password::hash(plaintext)?;
        let now = iso8601_from_millis(1_700_000_000_000);
        writer.execute(
            "INSERT INTO users (username, email, password_hash, bio, image, created_at)
             VALUES (?1, ?2, ?3, ?4, NULL, ?5)",
            params![username, email, hash, bio, now],
        )?;
        user_ids.push(writer.last_insert_rowid());
    }

    struct SeedArticle<'a> {
        title: &'a str,
        description: &'a str,
        body: &'a str,
        author_id: i64,
        tags: &'a [&'a str],
    }
    let articles: Vec<SeedArticle> = vec![
        SeedArticle {
            title: "Why Rust for Backend Services",
            description: "Memory safety without a garbage collector makes Rust a strong fit for long-running services.",
            body: "Rust gives us **memory safety** without a GC.\n\n## Benefits\n\n- predictable latency\n- tiny deployables\n- strong typing\n\n```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\nRead more at [the official site](https://www.rust-lang.org).",
            author_id: user_ids[0],
            tags: &["rust", "backend"],
        },
        SeedArticle {
            title: "SQLite Is All You Need",
            description: "A single file database with WAL mode can serve surprisingly large workloads.",
            body: "SQLite in WAL mode handles concurrency well for read-heavy workloads.\n\n* Keep it simple\n* Index what you query\n* Measure before optimizing",
            author_id: user_ids[0],
            tags: &["sqlite", "databases"],
        },
        SeedArticle {
            title: "Hello Conduit",
            description: "A first post exercising the RealWorld API.",
            body: "This is a seeded article so the application is not empty.\n\n![conduit](https://realworld-docs.netlify.app/img/logo.svg)",
            author_id: user_ids[1],
            tags: &["conduit"],
        },
    ];
    for article in articles {
        let created = iso8601_from_millis(1_700_100_000_000);
        let (title, description, body, author_id, tags) = (
            article.title,
            article.description,
            article.body,
            article.author_id,
            article.tags,
        );
        let slug = crate::slug::unique_slug(&base_slug(title), |candidate| {
            writer
                .query_row(
                    "SELECT 1 FROM articles WHERE slug = ?1",
                    params![candidate],
                    |_| Ok(true),
                )
                .unwrap_or(false)
        });
        writer.execute(
            "INSERT INTO articles (slug, title, description, body, author_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![slug, title, description, body, author_id, created],
        )?;
        let article_id = writer.last_insert_rowid();
        for tag in tags {
            writer.execute(
                "INSERT OR IGNORE INTO tags (name) VALUES (?1)",
                params![tag],
            )?;
            let tag_id: i64 =
                writer.query_row("SELECT id FROM tags WHERE name = ?1", params![tag], |row| {
                    row.get(0)
                })?;
            writer.execute(
                "INSERT OR IGNORE INTO article_tags (article_id, tag_id) VALUES (?1, ?2)",
                params![article_id, tag_id],
            )?;
        }
    }

    // Comments, favorites and follows. Resolve referenced articles by slug so
    // the seed never hard-codes row ids.
    let article_id = |slug: &str| -> rusqlite::Result<i64> {
        writer.query_row(
            "SELECT id FROM articles WHERE slug = ?1",
            rusqlite::params![slug],
            |row| row.get(0),
        )
    };
    let first_article = article_id("why-rust-for-backend-services")?;
    let second_article = article_id("sqlite-is-all-you-need")?;
    writer.execute(
        "INSERT INTO comments (article_id, author_id, body, created_at)
         VALUES (?1, ?2, 'Great post!', ?3)",
        params![
            first_article,
            user_ids[1],
            iso8601_from_millis(1_700_200_000_000)
        ],
    )?;
    writer.execute(
        "INSERT OR IGNORE INTO favorites (user_id, article_id, created_at) VALUES (?1, ?2, ?3)",
        params![
            user_ids[0],
            second_article,
            iso8601_from_millis(1_700_200_000_000)
        ],
    )?;
    if user_ids.len() == 2 {
        writer.execute(
            "INSERT OR IGNORE INTO follows (follower_id, followed_id, created_at) VALUES (?1, ?2, ?3)",
            params![user_ids[0], user_ids[1], iso8601_from_millis(1_700_200_000_000)],
        )?;
    }
    Ok(())
}
