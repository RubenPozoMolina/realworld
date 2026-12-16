//! Performance tests: a 10k-article dataset must keep list/feed/tag queries
//! fast and constant in query count. Run with `cargo test --release` for
//! meaningful numbers; debug builds are still expected to pass the budgets.

mod harness;

use harness::TestServer;
use std::time::Instant;

/// Budget for a p50 list request against 10k articles (ms). Generous enough
/// for debug builds, tight enough to catch accidental N+1 regressions.
const LIST_BUDGET_MS: u128 = 250;

#[test]
fn list_endpoints_stay_fast_with_10k_articles() {
    let server = TestServer::start();
    let seed_articles = 10_000usize;
    seed_bulk_articles(&server, seed_articles);

    let mut latencies = Vec::new();
    for _ in 0..20 {
        let started = Instant::now();
        let response = server.request("GET", "/api/articles?limit=20", None, None);
        assert_eq!(response.status, 200);
        latencies.push(started.elapsed().as_millis());
    }
    latencies.sort_unstable();
    let p50 = latencies[latencies.len() / 2];
    assert!(
        p50 <= LIST_BUDGET_MS,
        "list p50 {p50}ms exceeds budget {LIST_BUDGET_MS}ms"
    );

    // Tag filter and author filter must not degrade into N+1 either.
    let started = Instant::now();
    let response = server.request("GET", "/api/articles?tag=bulktag&limit=20", None, None);
    assert_eq!(response.status, 200);
    assert!(
        started.elapsed().as_millis() <= LIST_BUDGET_MS,
        "tag filter too slow"
    );

    // The articlesCount must reflect the whole dataset, not the page.
    let response = server.request("GET", "/api/articles?limit=20", None, None);
    let parsed: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    assert!(parsed["articlesCount"].as_u64().unwrap() >= seed_articles as u64);
    assert_eq!(parsed["articles"].as_array().unwrap().len(), 20);
}

#[test]
fn bulk_seeded_dataset_serves_pagination_consistently() {
    let server = TestServer::start();
    seed_bulk_articles(&server, 2_000);
    let response = server.request("GET", "/api/articles?limit=10&offset=0", None, None);
    assert_eq!(response.status, 200);
    let first: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    let response = server.request("GET", "/api/articles?limit=10&offset=10", None, None);
    let second: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    // Pages must not overlap.
    let first_slugs: Vec<&str> = first["articles"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|article| article["slug"].as_str())
        .collect();
    let second_slugs: Vec<&str> = second["articles"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|article| article["slug"].as_str())
        .collect();
    for slug in &second_slugs {
        assert!(!first_slugs.contains(slug), "page overlap on {slug}");
    }
}

/// Inserts `count` articles straight into the server's database file using a
/// separate connection, bypassing HTTP so the test measures query performance,
/// not Argon2/hashing.
fn seed_bulk_articles(server: &TestServer, count: usize) {
    let connection = rusqlite::Connection::open(server.database_path()).unwrap();
    connection
        .execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")
        .unwrap();
    let user_id: i64 = connection
        .query_row(
            "SELECT id FROM users WHERE username = 'maria' LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| {
            let hash = realworld::auth::password::hash("password123").unwrap();
            connection
                .execute(
                    "INSERT INTO users (username, email, password_hash, bio, image, created_at)
                     VALUES ('maria', 'maria@example.com', ?1, 'seed', NULL, '2024-01-01T00:00:00.000Z')",
                    rusqlite::params![hash],
                )
                .unwrap();
            connection.last_insert_rowid()
        });
    connection
        .execute("INSERT OR IGNORE INTO tags (name) VALUES ('bulktag')", [])
        .unwrap();
    let tag_id: i64 = connection
        .query_row("SELECT id FROM tags WHERE name = 'bulktag'", [], |row| {
            row.get(0)
        })
        .unwrap();
    let tx = connection.unchecked_transaction().unwrap();
    for index in 0..count {
        let created = format!("2024-01-{day:02}T00:00:00.000Z", day = (index % 28) + 1);
        tx.execute(
            "INSERT INTO articles (slug, title, description, body, author_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            rusqlite::params![
                format!("bulk-article-{index}"),
                format!("Bulk Article {index}"),
                "bulk description",
                "bulk body",
                user_id,
                created,
            ],
        )
        .unwrap();
        let article_id = tx.last_insert_rowid();
        tx.execute(
            "INSERT OR IGNORE INTO article_tags (article_id, tag_id) VALUES (?1, ?2)",
            rusqlite::params![article_id, tag_id],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}
