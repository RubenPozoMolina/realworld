//! Security integration tests: SQL injection, traversal, XSS payload
//! storage, security headers, rate limiting, token tampering, config
//! fail-fast. Every assertion describes an attack that must fail.

mod harness;

use harness::TestServer;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn test_username(base: &str) -> String {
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
        "register {username}: {} {}",
        response.status, response.body
    );
    response.json()["user"].clone()
}

// ---------------------------------------------------------------------------
// SQL injection
// ---------------------------------------------------------------------------

#[test]
fn sql_injection_in_query_params_is_harmless() {
    let server = TestServer::start();
    for payload in [
        "' OR '1'='1",
        "'; DROP TABLE users; --",
        "\" UNION SELECT 1,2,3 --",
        "%27%20OR%201%3D1",
    ] {
        let response = server.request(
            "GET",
            &format!("/api/articles?author={payload}"),
            None,
            None,
        );
        assert!(
            response.status == 200 || response.status == 400 || response.status == 422,
            "author filter payload {payload}: {}",
            response.status
        );
        let response = server.request("GET", &format!("/api/articles?tag={payload}"), None, None);
        assert!(response.status == 200 || response.status == 400 || response.status == 422);
        let response = server.request(
            "GET",
            &format!("/api/articles?favorited={payload}"),
            None,
            None,
        );
        assert!(response.status == 200 || response.status == 400 || response.status == 422);
    }
    // The database still works afterwards: registration and login survive.
    let username = test_username("sqli-survivor");
    let user = register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    let body =
        format!(r#"{{"user":{{"email":"{username}@example.com","password":"password123"}}}}"#);
    let response = server.request("POST", "/api/users/login", Some(&body), None);
    assert_eq!(response.status, 200);
    assert!(user["token"].as_str().is_some());
}

#[test]
fn sql_injection_in_request_bodies_is_harmless() {
    let server = TestServer::start();
    let username = test_username("sqli-body");
    let user = register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    let token = user["token"].as_str().unwrap().to_string();
    let payloads = [
        r#"{"article":{"title":"'; DROP TABLE articles; --","description":"d","body":"b","tagList":[]}}"#,
        r#"{"article":{"title":"x","description":"\",\"username\":\"admin","body":"b","tagList":[]}}"#,
        r#"{"comment":{"body":"'); DELETE FROM users; --"}}"#,
    ];
    for payload in payloads {
        let response = server.request("POST", "/api/articles", Some(payload), Some(&token));
        assert!(
            response.status == 200 || response.status == 422,
            "{payload}: {}",
            response.body
        );
    }
    // Comments payload targets a real article.
    let body = r#"{"article":{"title":"SQLi target","description":"d","body":"b","tagList":[]}}"#;
    let response = server.request("POST", "/api/articles", Some(body), Some(&token));
    let slug = response.json()["article"]["slug"]
        .as_str()
        .unwrap()
        .to_string();
    let body = r#"{"comment":{"body":"'); DROP TABLE comments; --"}}"#;
    let response = server.request(
        "POST",
        &format!("/api/articles/{slug}/comments"),
        Some(body),
        Some(&token),
    );
    assert_eq!(response.status, 200);
    // Tables survive.
    let response = server.request("GET", "/api/health", None, None);
    assert_eq!(response.status, 200);
    let response = server.request("GET", &format!("/api/articles/{slug}/comments"), None, None);
    assert_eq!(response.status, 200);
}

// ---------------------------------------------------------------------------
// Malformed input handling
// ---------------------------------------------------------------------------

#[test]
fn malformed_json_is_rejected_without_leaking_internals() {
    let server = TestServer::start();
    for payload in [
        "{",
        "not json at all",
        "",
        "[1,2,3]",
        "null",
        "{\"article\": 5}",
    ] {
        let response = server.request("POST", "/api/articles", Some(payload), None);
        assert!(
            response.status == 401 || response.status == 422,
            "{payload}: {}",
            response.body
        );
        assert!(
            !response.body.contains("rusqlite"),
            "internal detail leaked: {}",
            response.body
        );
        assert!(
            !response.body.contains("thread"),
            "internal detail leaked: {}",
            response.body
        );
    }
}

#[test]
fn oversized_body_is_rejected() {
    let server = TestServer::start();
    // The body limit is enforced before a single byte is parsed, so an
    // unauthenticated oversized request never reaches a handler. The server
    // answers 413 (over the 1 MiB article limit) or 422 (title validation);
    // either verdict must keep the server healthy afterwards.
    // 2 MiB body: over the 1 MiB article limit, so the server must answer
    // 413 before reading or parsing a single byte.
    let huge_title = "x".repeat(2 * 1024 * 1024);
    let body = format!(
        r#"{{"article":{{"title":"{huge_title}","description":"d","body":"b","tagList":[]}}}}"#
    );
    assert!(body.len() > 1024 * 1024);
    let response = server.request("POST", "/api/articles", Some(&body), None);
    assert_eq!(response.status, 413, "{}", response.body);
    let response = server.request("GET", "/api/health", None, None);
    assert_eq!(response.status, 200);
}

#[test]
fn wrong_content_type_is_rejected() {
    let server = TestServer::start();
    let mut stream = std::net::TcpStream::connect(server.address()).unwrap();
    use std::io::Write;
    let body = r#"{"article":{"title":"t","description":"d","body":"b"}}"#;
    let request = format!(
        "POST /api/articles HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut buffer = String::new();
    use std::io::Read;
    stream.read_to_string(&mut buffer).unwrap();
    assert!(
        buffer.starts_with("HTTP/1.1 422"),
        "got: {}",
        &buffer[..buffer.len().min(80)]
    );
}

// ---------------------------------------------------------------------------
// Stored XSS payloads round-trip as inert JSON
// ---------------------------------------------------------------------------

#[test]
fn stored_xss_payloads_are_returned_unchanged_as_json() {
    let server = TestServer::start();
    let username = test_username("xssuser");
    let user = register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    let token = user["token"].as_str().unwrap().to_string();
    let payload = "<script>alert('xss')</script>";
    let body = format!(
        r#"{{"article":{{"title":"{payload}","description":"d","body":"b","tagList":[]}}}}"#
    );
    let response = server.request("POST", "/api/articles", Some(&body), Some(&token));
    assert_eq!(response.status, 200, "{}", response.body);
    // The stored title must come back verbatim inside a JSON string (the
    // frontend escapes it via textContent; the JSON layer never interprets it).
    let response = server.request("GET", "/api/articles", None, None);
    assert!(response.body.contains("<script>alert('xss')</script>"));
    // JSON remains valid parseable output.
    let parsed: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(parsed["articles"][0]["title"], payload);
}

// ---------------------------------------------------------------------------
// Static server traversal
// ---------------------------------------------------------------------------

#[test]
fn path_traversal_never_escapes_the_asset_root() {
    let server = TestServer::start();
    for path in [
        "/../etc/passwd",
        "/..%2f..%2fetc/passwd",
        "/%2e%2e%2f%2e%2e%2fetc/passwd",
        "/..\\..\\windows\\win.ini",
        "/./../secret",
        "//etc/passwd",
        "/.env",
        "/.git/config",
        "/Cargo.toml",
    ] {
        let response = server.request("GET", path, None, None);
        // The resolver maps traversal attempts to an impossible path that
        // falls back to the SPA shell; either way no file content escapes.
        assert!(
            response.status == 404 || response.status == 400 || response.status == 200,
            "traversal {path} returned {}",
            response.status
        );
        assert!(
            !response.body.contains("root:"),
            "traversal leaked file content for {path}"
        );
        if response.status == 200 {
            assert_eq!(
                response.body,
                std::fs::read_to_string("web/index.html").unwrap_or_default(),
                "traversal {path} served something other than the SPA shell"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Security headers
// ---------------------------------------------------------------------------

#[test]
fn security_headers_are_present_on_api_and_static_responses() {
    let server = TestServer::start();
    let response = server.request("GET", "/api/health", None, None);
    for header in [
        "content-security-policy",
        "x-content-type-options",
        "referrer-policy",
        "cross-origin-opener-policy",
        "cross-origin-resource-policy",
    ] {
        assert!(
            response.headers.contains_key(header),
            "missing {header} on API response"
        );
    }
    assert_eq!(
        response
            .headers
            .get("x-content-type-options")
            .map(String::as_str),
        Some("nosniff")
    );
    let response = server.request("GET", "/index.html", None, None);
    assert_eq!(response.status, 200);
    assert!(response.headers.contains_key("content-security-policy"));
}

#[test]
fn authenticated_responses_use_no_store() {
    let server = TestServer::start();
    let username = test_username("nostore");
    let user = register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    let token = user["token"].as_str().unwrap().to_string();
    let response = server.request("GET", "/api/user", None, Some(&token));
    assert_eq!(response.status, 200);
    assert_eq!(
        response.headers.get("cache-control").map(String::as_str),
        Some("no-store")
    );
}

// ---------------------------------------------------------------------------
// Token tampering
// ---------------------------------------------------------------------------

#[test]
fn tampered_tokens_are_rejected() {
    let server = TestServer::start();
    let username = test_username("tamper");
    let user = register(
        &server,
        &username,
        &format!("{username}@example.com"),
        "password123",
    );
    let token = user["token"].as_str().unwrap().to_string();
    // Valid request first.
    let response = server.request("GET", "/api/user", None, Some(&token));
    assert_eq!(response.status, 200);
    // Flip the last character of the signature.
    let mut chars: Vec<char> = token.chars().collect();
    let last = chars.len() - 1;
    chars[last] = if chars[last] == 'a' { 'b' } else { 'a' };
    let tampered: String = chars.into_iter().collect();
    let response = server.request("GET", "/api/user", None, Some(&tampered));
    assert_eq!(response.status, 401);
    // alg=none forged token.
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#);
    let forged = format!("{header}.{token}");
    let response = server.request("GET", "/api/user", None, Some(&forged));
    assert_eq!(response.status, 401);
    // Empty and garbage tokens.
    for garbage in ["", "a", "a.b", "a.b.c.d"] {
        let response = server.request("GET", "/api/user", None, Some(garbage));
        assert_eq!(response.status, 401);
    }
}

// ---------------------------------------------------------------------------
// Rate limiting and lockout
// ---------------------------------------------------------------------------

#[test]
fn weak_jwt_secret_is_refused_by_config_validation() {
    assert!(realworld::config::validate_jwt_secret("").is_err());
    assert!(realworld::config::validate_jwt_secret("short").is_err());
    // A placeholder containing a known weak word is refused even when long.
    assert!(realworld::config::validate_jwt_secret(&"password".repeat(8)).is_err());
    assert!(realworld::config::validate_jwt_secret(&"changeme".repeat(8)).is_err());
    // A strong random-looking secret is accepted.
    assert!(
        realworld::config::validate_jwt_secret(&"a1b2c3d4e5f60718293a4b5c6d7e8f90".repeat(2))
            .is_ok()
    );
}
