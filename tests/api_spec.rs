//! End-to-end tests of the RealWorld REST API contract: response shapes,
//! status codes, pagination, authorization rules.

mod harness;

use harness::TestServer;

/// Each test gets a uniquely-named user so tests never collide on usernames.
fn test_username(base: &str) -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    format!(
        "{base}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

fn register(server: &TestServer, username: &str, email: &str, password: &str) -> serde_json::Value {
    let body = format!(
        r#"{{"user":{{"username":"{username}","email":"{email}","password":"{password}"}}}}"#
    );
    let response = server.request("POST", "/api/users", Some(&body), None);
    assert_eq!(
        response.status, 200,
        "register {username}: status={} body={}",
        response.status, response.body
    );
    response.json()["user"].clone()
}

#[test]
fn health_endpoint_reports_ok() {
    let server = TestServer::start();
    let response = server.request("GET", "/api/health", None, None);
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["status"], "ok");
}

#[test]
fn register_returns_user_object() {
    let server = TestServer::start();
    let username = test_username("alice");
    let user = register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    assert_eq!(user["username"], username);
    assert_eq!(user["email"], format!("{username}@example.com"));
    assert!(user["token"].as_str().unwrap().contains('.'));
    assert!(user["bio"].is_null());
    assert!(user["image"].is_null());
}

#[test]
fn login_with_seeded_credentials() {
    let server = TestServer::start();
    let body = r#"{"user":{"email":"maria@example.com","password":"password123"}}"#;
    let response = server.request("POST", "/api/users/login", Some(body), None);
    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(response.json()["user"]["username"], "maria");
}

#[test]
fn login_wrong_password_is_401() {
    let server = TestServer::start();
    let body = r#"{"user":{"email":"maria@example.com","password":"wrong-password"}}"#;
    let response = server.request("POST", "/api/users/login", Some(body), None);
    assert_eq!(response.status, 401);
    assert!(
        response.json()["errors"]
            .get("email or password is incorrect")
            .is_some()
            || response.body.contains("email or password is incorrect")
    );
}

#[test]
fn current_user_requires_token() {
    let server = TestServer::start();
    let response = server.request("GET", "/api/user", None, None);
    assert_eq!(response.status, 401);
}

#[test]
fn update_user_changes_username_and_email() {
    let server = TestServer::start();
    let username = test_username("bob");
    let user = register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    let token = user["token"].as_str().unwrap();
    let body = r#"{"user":{"username":"bobby","email":"bobby@example.com"}}"#;
    let response = server.request("PUT", "/api/user", Some(body), Some(token));
    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(response.json()["user"]["username"], "bobby");
    assert_eq!(response.json()["user"]["email"], "bobby@example.com");
}

#[test]
fn article_crud_flow() {
    let server = TestServer::start();
    let username = test_username("carol");
    let user = register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    let token = user["token"].as_str().unwrap();

    // Create
    let body = r#"{"article":{"title":"My First Post","description":"A summary","body":"The body","tagList":["rust","sqlite"]}}"#;
    let response = server.request("POST", "/api/articles", Some(body), Some(token));
    assert_eq!(response.status, 200, "{}", response.body);
    let article = response.json()["article"].clone();
    assert_eq!(article["slug"], "my-first-post");
    assert_eq!(article["title"], "My First Post");
    assert_eq!(article["author"]["username"], username);
    assert_eq!(article["favorited"], false);
    assert_eq!(article["favoritesCount"], 0);
    let slug = article["slug"].as_str().unwrap().to_string();

    // Read
    let response = server.request("GET", &format!("/api/articles/{slug}"), None, None);
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["article"]["title"], "My First Post");

    // Update (title change re-derives the slug)
    let body = r#"{"article":{"title":"Renamed Post"}}"#;
    let response = server.request(
        "PUT",
        &format!("/api/articles/{slug}"),
        Some(body),
        Some(token),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(response.json()["article"]["slug"], "renamed-post");

    // Delete
    let response = server.request("DELETE", "/api/articles/renamed-post", None, Some(token));
    assert_eq!(response.status, 204);
    let response = server.request("GET", "/api/articles/renamed-post", None, None);
    assert_eq!(response.status, 404);
}

#[test]
fn non_author_cannot_modify_or_delete() {
    let server = TestServer::start();
    let owner_name = test_username("owner");
    let intruder_name = test_username("intruder");
    let owner = register(
        &server,
        &owner_name,
        &format!("{owner_name}@example.com"),
        "password123",
    );
    let other = register(
        &server,
        &intruder_name,
        &format!("{intruder_name}@example.com"),
        "password123",
    );
    let owner_token = owner["token"].as_str().unwrap();
    let other_token = other["token"].as_str().unwrap();

    let body = r#"{"article":{"title":"Private","description":"d","body":"b","tagList":[]}}"#;
    let response = server.request("POST", "/api/articles", Some(body), Some(owner_token));
    let slug = response.json()["article"]["slug"]
        .as_str()
        .unwrap()
        .to_string();

    let response = server.request(
        "DELETE",
        &format!("/api/articles/{slug}"),
        None,
        Some(other_token),
    );
    assert_eq!(response.status, 403);
    let response = server.request(
        "PUT",
        &format!("/api/articles/{slug}"),
        Some(body),
        Some(other_token),
    );
    assert_eq!(response.status, 403);
}

#[test]
fn comments_flow() {
    let server = TestServer::start();
    let username = test_username("dave");
    let user = register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    let token = user["token"].as_str().unwrap();

    let body = r#"{"article":{"title":"Discuss","description":"d","body":"b","tagList":[]}}"#;
    let response = server.request("POST", "/api/articles", Some(body), Some(token));
    let slug = response.json()["article"]["slug"]
        .as_str()
        .unwrap()
        .to_string();

    let body = r#"{"comment":{"body":"First!"}}"#;
    let response = server.request(
        "POST",
        &format!("/api/articles/{slug}/comments"),
        Some(body),
        Some(token),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let comment = response.json()["comment"].clone();
    assert_eq!(comment["body"], "First!");
    assert_eq!(comment["author"]["username"], username);
    let comment_id = comment["id"].as_u64().unwrap();

    let response = server.request("GET", &format!("/api/articles/{slug}/comments"), None, None);
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["comments"].as_array().unwrap().len(), 1);

    let response = server.request(
        "DELETE",
        &format!("/api/articles/{slug}/comments/{comment_id}"),
        None,
        Some(token),
    );
    assert_eq!(response.status, 204);
    let response = server.request("GET", &format!("/api/articles/{slug}/comments"), None, None);
    assert_eq!(response.json()["comments"].as_array().unwrap().len(), 0);
}

#[test]
fn favorite_toggle_and_count() {
    let server = TestServer::start();
    let author_name = test_username("writer");
    let reader_name = test_username("reader");
    let author = register(
        &server,
        &author_name,
        &format!("{author_name}@example.com"),
        "password123",
    );
    let reader = register(
        &server,
        &reader_name,
        &format!("{reader_name}@example.com"),
        "password123",
    );
    let author_token = author["token"].as_str().unwrap();
    let reader_token = reader["token"].as_str().unwrap();

    let body = r#"{"article":{"title":"Fav me","description":"d","body":"b","tagList":[]}}"#;
    let response = server.request("POST", "/api/articles", Some(body), Some(author_token));
    let created = response.json()["article"].clone();
    assert_eq!(created["slug"], "fav-me", "{}", response.body);
    let slug = created["slug"].as_str().unwrap().to_string();

    let response = server.request(
        "POST",
        &format!("/api/articles/{slug}/favorite"),
        None,
        Some(reader_token),
    );
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["article"]["favorited"], true);
    assert_eq!(response.json()["article"]["favoritesCount"], 1);

    // Idempotent
    let response = server.request(
        "POST",
        &format!("/api/articles/{slug}/favorite"),
        None,
        Some(reader_token),
    );
    assert_eq!(response.json()["article"]["favoritesCount"], 1);

    let response = server.request(
        "DELETE",
        &format!("/api/articles/{slug}/favorite"),
        None,
        Some(reader_token),
    );
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["article"]["favorited"], false);
    assert_eq!(response.json()["article"]["favoritesCount"], 0);
}

#[test]
fn profile_and_follow() {
    let server = TestServer::start();
    let maria_name = test_username("maria2");
    let john_name = test_username("john2");
    let maria = register(
        &server,
        &maria_name,
        &format!("{maria_name}@example.com"),
        "password123",
    );
    let john = register(
        &server,
        &john_name,
        &format!("{john_name}@example.com"),
        "password123",
    );
    let _maria_token = maria["token"].as_str().unwrap();
    let john_token = john["token"].as_str().unwrap();

    let response = server.request("GET", &format!("/api/profiles/{maria_name}"), None, None);
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["profile"]["username"], maria_name);
    assert_eq!(response.json()["profile"]["following"], false);

    let response = server.request(
        "POST",
        &format!("/api/profiles/{maria_name}/follow"),
        None,
        Some(john_token),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(response.json()["profile"]["following"], true);

    let response = server.request(
        "GET",
        &format!("/api/profiles/{maria_name}"),
        None,
        Some(john_token),
    );
    assert_eq!(response.json()["profile"]["following"], true);

    let response = server.request(
        "DELETE",
        &format!("/api/profiles/{maria_name}/follow"),
        None,
        Some(john_token),
    );
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["profile"]["following"], false);
}

#[test]
fn self_follow_is_rejected() {
    let server = TestServer::start();
    let username = test_username("selfie");
    let user = register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    let token = user["token"].as_str().unwrap();
    let response = server.request(
        "POST",
        &format!("/api/profiles/{username}/follow"),
        None,
        Some(token),
    );
    assert_eq!(response.status, 422);
}

#[test]
fn feed_requires_auth_and_shows_followed_articles() {
    let server = TestServer::start();
    let maria_name = test_username("maria3");
    let john_name = test_username("john3");
    let maria = register(
        &server,
        &maria_name,
        &format!("{maria_name}@example.com"),
        "password123",
    );
    let john = register(
        &server,
        &john_name,
        &format!("{john_name}@example.com"),
        "password123",
    );
    let maria_token = maria["token"].as_str().unwrap();
    let john_token = john["token"].as_str().unwrap();

    let body = r#"{"article":{"title":"From Maria","description":"d","body":"b","tagList":[]}}"#;
    server.request("POST", "/api/articles", Some(body), Some(maria_token));

    let response = server.request("GET", "/api/articles/feed", None, None);
    assert_eq!(response.status, 401);

    // John follows Maria, then sees her article in the feed.
    server.request(
        "POST",
        &format!("/api/profiles/{maria_name}/follow"),
        None,
        Some(john_token),
    );
    let response = server.request("GET", "/api/articles/feed", None, Some(john_token));
    assert_eq!(response.status, 200);
    let body = response.json();
    let titles: Vec<&str> = body["articles"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["title"].as_str())
        .collect();
    assert!(titles.contains(&"From Maria"), "feed titles: {titles:?}");
}

#[test]
fn article_list_filters() {
    let server = TestServer::start();
    let username = test_username("tagger");
    let user = register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    let token = user["token"].as_str().unwrap();
    let body =
        r#"{"article":{"title":"Tagged","description":"d","body":"b","tagList":["rust","api"]}}"#;
    server.request("POST", "/api/articles", Some(body), Some(token));

    let response = server.request("GET", "/api/articles?tag=rust", None, None);
    assert_eq!(response.status, 200);
    assert!(response.json()["articlesCount"].as_u64().unwrap() >= 1);

    let response = server.request("GET", "/api/articles?tag=nonexistent-tag", None, None);
    assert_eq!(response.json()["articlesCount"], 0);
    assert_eq!(response.json()["articles"].as_array().unwrap().len(), 0);

    let response = server.request(
        "GET",
        &format!("/api/articles?author={username}"),
        None,
        None,
    );
    assert!(response.json()["articlesCount"].as_u64().unwrap() >= 1);
}

#[test]
fn tags_endpoint_lists_tags() {
    let server = TestServer::start();
    let response = server.request("GET", "/api/tags", None, None);
    assert_eq!(response.status, 200);
    let body = response.json();
    // The official spec returns a bare array of tag names.
    let tags = body.as_array().expect("tags response must be a JSON array");
    assert!(!tags.is_empty());
    // Seed data includes "rust".
    assert!(tags.iter().any(|t| t == "rust"));
}

#[test]
fn validation_errors_are_422_with_field_keys() {
    let server = TestServer::start();
    let body = r#"{"user":{"username":"","email":"not-an-email","password":"short"}}"#;
    let response = server.request("POST", "/api/users", Some(body), None);
    assert_eq!(response.status, 422, "{}", response.body);
    let errors = response.json()["errors"].clone();
    assert!(errors.get("username").is_some(), "errors: {errors}");
    assert!(errors.get("email").is_some());
    assert!(errors.get("password").is_some());
}

#[test]
fn duplicate_registration_is_rejected() {
    let server = TestServer::start();
    let username = test_username("dup");
    register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    let body = format!(
        "{{\"user\":{{\"username\":\"{username}2\",\"email\":\"{username}@example.com\",\"password\":\"password123\"}}}}"
    );
    let response = server.request("POST", "/api/users", Some(&body), None);
    assert_eq!(response.status, 422);
    assert!(
        response.body.contains("has already been taken"),
        "{}",
        response.body
    );
}

#[test]
fn unknown_routes_are_404() {
    let server = TestServer::start();
    let response = server.request("GET", "/api/nope", None, None);
    assert_eq!(response.status, 404);
}

#[test]
fn security_headers_present_on_all_responses() {
    let server = TestServer::start();
    for (method, path) in [("GET", "/api/health"), ("GET", "/"), ("GET", "/api/nope")] {
        let response = server.request(method, path, None, None);
        assert!(
            response.headers.contains_key("x-content-type-options"),
            "{method} {path}"
        );
        assert!(
            response.headers.contains_key("content-security-policy"),
            "{method} {path}"
        );
        assert!(
            response.headers.contains_key("referrer-policy"),
            "{method} {path}"
        );
    }
}
