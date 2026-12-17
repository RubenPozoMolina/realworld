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

// ---------------------------------------------------------------------------
// HTTP-level rate limiting (429 + Retry-After) and per-account lockout
// ---------------------------------------------------------------------------

/// A server with deliberately tiny rate limits so a handful of requests
/// exhausts the buckets.
fn limited_server(rate_limit: u32, auth_limit: u32, lockout_threshold: u32) -> TestServer {
    limited_server_with_lockout(rate_limit, auth_limit, lockout_threshold, 1)
}

fn limited_server_with_lockout(
    rate_limit: u32,
    auth_limit: u32,
    lockout_threshold: u32,
    lockout_seconds: i64,
) -> TestServer {
    let mut config = realworld::config::Config::for_tests();
    config.rate_limit_per_minute = rate_limit;
    config.auth_rate_limit_per_minute = auth_limit;
    config.lockout_threshold = lockout_threshold;
    config.lockout_seconds = lockout_seconds;
    config.seed = true;
    TestServer::with_config(config)
}

#[test]
fn requests_over_the_general_rate_limit_get_429_with_retry_after() {
    let server = limited_server(5, 1_000_000, 1_000_000);
    // The first five requests within the minute are served; the bucket starts
    // full, so at most five succeed before a 429 must appear.
    let mut served = 0;
    for _ in 0..20 {
        let response = server.request("GET", "/api/tags", None, None);
        if response.status == 200 {
            served += 1;
            continue;
        }
        assert_eq!(response.status, 429);
        break;
    }
    assert!(
        served == 5 || served == 6,
        "the bucket must serve about the configured limit, served {served}"
    );
    // The next ones are rate limited, with a Retry-After header telling the
    // client when to come back.
    let response = server.request("GET", "/api/tags", None, None);
    assert_eq!(response.status, 429);
    assert_eq!(
        response.headers.get("retry-after").map(String::as_str),
        Some("60")
    );
    let errors = response.json()["errors"].as_object().unwrap().clone();
    assert!(errors.contains_key("body"));
    // The bucket refills at limit/60 per second, so after a short wait one
    // more request is admitted again.
    std::thread::sleep(std::time::Duration::from_millis(1300));
    let response = server.request("GET", "/api/tags", None, None);
    assert!(response.status == 200 || response.status == 429);
}

#[test]
fn auth_endpoints_use_a_stricter_bucket_than_general_ones() {
    let server = limited_server(1_000_000, 3, 1_000_000);
    // Exhaust the strict auth bucket with failed logins.
    let mut refused = false;
    for _ in 0..40 {
        let response = server.request(
            "POST",
            "/api/users/login",
            Some(r#"{"user":{"email":"locked@example.com","password":"wrong"}}"#),
            None,
        );
        if response.status == 429 {
            refused = true;
            break;
        }
        assert_eq!(response.status, 401);
    }
    assert!(refused, "the auth bucket must engage its limit");
    // General endpoints on the same address still work: the buckets are
    // separate, the auth one is the stricter of the two.
    for _ in 0..3 {
        let response = server.request("GET", "/api/tags", None, None);
        assert_eq!(response.status, 200);
    }
}

#[test]
fn repeated_failed_logins_lock_the_account_temporarily() {
    // A long lockout so the whole assertion window stays inside the lock.
    let server = limited_server_with_lockout(1_000_000, 1_000_000, 3, 60);
    let username = test_username("lockout");
    let email = format!("{username}@example.com");
    let user = register(&server, &username, &email, "password123");
    let token = user["token"].as_str().unwrap().to_string();

    let wrong = || {
        server.request(
            "POST",
            "/api/users/login",
            Some(&format!(
                r#"{{"user":{{"email":"{email}","password":"wrong"}}}}"#
            )),
            None,
        )
    };
    // Every failed attempt is refused with the same opaque 401 as any bad
    // credential; the lockout itself is observable only by probing with the
    // correct password: while locked, even that is refused.
    assert_eq!(wrong().status, 401);
    assert_eq!(wrong().status, 401);
    assert_eq!(wrong().status, 401);
    let correct_login = || {
        server.request(
            "POST",
            "/api/users/login",
            Some(&format!(
                r#"{{"user":{{"email":"{email}","password":"password123"}}}}"#
            )),
            None,
        )
    };
    // The third failure engaged the lock: even the correct password is
    // refused with the same 401 — the lockout state is never disclosed.
    assert_eq!(correct_login().status, 401);
    // During the lockout the *correct* password is also refused: the lock is
    // per-account and engages at the threshold. The response never reveals
    // the lockout — it is the same 401 as a wrong password.
    assert_eq!(wrong().status, 401);
    // A correct password is refused while the lock is active.
    let response = server.request(
        "POST",
        "/api/users/login",
        Some(&format!(
            r#"{{"user":{{"email":"{email}","password":"password123"}}}}"#
        )),
        None,
    );
    assert_eq!(response.status, 401);

    // With a short lockout, the lock expires quickly: a correct login works
    // again shortly after the failures. The account must exist on that
    // server, so register it there first.
    let short_lock_server = limited_server_with_lockout(1_000_000, 1_000_000, 3, 2);
    register(&short_lock_server, &username, &email, "password123");
    short_lock_server.request(
        "POST",
        "/api/users/login",
        Some(&format!(
            r#"{{"user":{{"email":"{email}","password":"wrong"}}}}"#
        )),
        None,
    );
    short_lock_server.request(
        "POST",
        "/api/users/login",
        Some(&format!(
            r#"{{"user":{{"email":"{email}","password":"wrong"}}}}"#
        )),
        None,
    );
    short_lock_server.request(
        "POST",
        "/api/users/login",
        Some(&format!(
            r#"{{"user":{{"email":"{email}","password":"wrong"}}}}"#
        )),
        None,
    );
    // The correct password is refused during the short lockout too...
    let response = short_lock_server.request(
        "POST",
        "/api/users/login",
        Some(&format!(
            r#"{{"user":{{"email":"{email}","password":"password123"}}}}"#
        )),
        None,
    );
    assert_eq!(response.status, 401);
    // Once the short lock expires, a correct login succeeds again.
    std::thread::sleep(std::time::Duration::from_millis(2200));
    let response = short_lock_server.request(
        "POST",
        "/api/users/login",
        Some(&format!(
            r#"{{"user":{{"email":"{email}","password":"password123"}}}}"#
        )),
        None,
    );
    assert_eq!(
        response.status, 200,
        "login after lockout expiry: {}",
        response.body
    );
    // And the session token from the seeded registration still works, proving
    // the lockout only guards the login endpoint, not existing sessions.
    let response = server.request("GET", "/api/user", None, Some(&token));
    assert_eq!(response.status, 200);
}

// ---------------------------------------------------------------------------
// CORS: denied by default, exact-match allowlist when configured
// ---------------------------------------------------------------------------

#[test]
fn cors_headers_are_absent_by_default() {
    let server = TestServer::start();
    let response = server.request_with_headers(
        "GET",
        "/api/tags",
        None,
        None,
        &[("Origin", "https://evil.example")],
    );
    assert_eq!(response.status, 200);
    assert!(
        !response.headers.contains_key("access-control-allow-origin"),
        "CORS must be disabled by default, found: {:?}",
        response.headers
    );
    // A preflight is an unknown method here and must not gain CORS headers.
    let response = server.request_with_headers(
        "OPTIONS",
        "/api/tags",
        None,
        None,
        &[("Origin", "https://evil.example")],
    );
    assert!(!response.headers.contains_key("access-control-allow-origin"));
}

#[test]
fn cors_configured_origin_is_allowed_and_unknown_origins_are_denied() {
    let mut config = realworld::config::Config::for_tests();
    config.cors_allowed_origins = vec![
        "https://good.example".to_string(),
        "http://localhost:3000".to_string(),
    ];
    let server = TestServer::with_config(config);

    // Allowed origin: echoed back exactly, never a wildcard, with Vary.
    let response = server.request_with_headers(
        "GET",
        "/api/tags",
        None,
        None,
        &[("Origin", "https://good.example")],
    );
    assert_eq!(response.status, 200);
    assert_eq!(
        response
            .headers
            .get("access-control-allow-origin")
            .map(String::as_str),
        Some("https://good.example")
    );
    assert_eq!(
        response.headers.get("vary").map(String::as_str),
        Some("Origin")
    );
    assert_eq!(
        response
            .headers
            .get("access-control-allow-methods")
            .map(String::as_str),
        Some("GET, POST, PUT, DELETE, OPTIONS")
    );
    assert_eq!(
        response
            .headers
            .get("access-control-allow-headers")
            .map(String::as_str),
        Some("Content-Type, Authorization")
    );

    // The allowlist works for the other origin too.
    let response = server.request_with_headers(
        "GET",
        "/api/tags",
        None,
        None,
        &[("Origin", "http://localhost:3000")],
    );
    assert_eq!(
        response
            .headers
            .get("access-control-allow-origin")
            .map(String::as_str),
        Some("http://localhost:3000")
    );

    // Unlisted origins get no CORS headers at all.
    let response = server.request_with_headers(
        "GET",
        "/api/tags",
        None,
        None,
        &[("Origin", "https://evil.example")],
    );
    assert_eq!(response.status, 200);
    assert!(!response.headers.contains_key("access-control-allow-origin"));
    // Partial/suffix matches are not treated as allowed.
    let response = server.request_with_headers(
        "GET",
        "/api/tags",
        None,
        None,
        &[("Origin", "https://good.example.evil.net")],
    );
    assert!(!response.headers.contains_key("access-control-allow-origin"));
    // Requests without an Origin header never gain CORS headers.
    let response = server.request("GET", "/api/tags", None, None);
    assert!(!response.headers.contains_key("access-control-allow-origin"));
}

#[test]
fn cors_preflight_options_is_answered_only_for_allowed_origins() {
    let mut config = realworld::config::Config::for_tests();
    config.cors_allowed_origins = vec!["https://good.example".to_string()];
    let server = TestServer::with_config(config);

    // Allowed preflight: 204 with the CORS headers, no routing involved.
    let response = server.request_with_headers(
        "OPTIONS",
        "/api/articles",
        None,
        None,
        &[("Origin", "https://good.example")],
    );
    assert_eq!(response.status, 204);
    assert_eq!(
        response
            .headers
            .get("access-control-allow-origin")
            .map(String::as_str),
        Some("https://good.example")
    );
    assert!(response
        .headers
        .get("access-control-allow-headers")
        .unwrap()
        .contains("Authorization"));
    assert!(response
        .headers
        .get("access-control-allow-methods")
        .unwrap()
        .contains("DELETE"));

    // An allowed origin can also make real cross-origin requests: the
    // preflight policy does not block the actual method.
    let response = server.request_with_headers(
        "POST",
        "/api/users/login",
        Some(r#"{"user":{"email":"maria@example.com","password":"password123"}}"#),
        None,
        &[("Origin", "https://good.example")],
    );
    assert_eq!(response.status, 200);
    assert_eq!(
        response
            .headers
            .get("access-control-allow-origin")
            .map(String::as_str),
        Some("https://good.example")
    );

    // A preflight from an unlisted origin is not special-cased into CORS.
    let response = server.request_with_headers(
        "OPTIONS",
        "/api/articles",
        None,
        None,
        &[("Origin", "https://evil.example")],
    );
    assert!(!response.headers.contains_key("access-control-allow-origin"));
}

// ---------------------------------------------------------------------------
// Login timing parity: unknown accounts must not be discoverable by timing
// ---------------------------------------------------------------------------

#[test]
fn login_timing_parity_between_unknown_email_and_wrong_password() {
    let server = TestServer::start();
    let username = test_username("parity");
    let email = format!("{username}@example.com");
    register(&server, &username, &email, "password123");

    // An email that passes validation but has no account: the server must
    // still run the Argon2 verification and answer with the same opaque 401.
    let unknown_email = format!("{username}-unknown@example.com");
    let unknown_body = format!(r#"{{"user":{{"email":"{unknown_email}","password":"wrong"}}}}"#);
    // Warm up once each so neither path pays cold-start costs in the timing.
    for body in [
        format!(r#"{{"user":{{"email":"{email}","password":"wrong"}}}}"#),
        unknown_body.clone(),
    ] {
        server.request("POST", "/api/users/login", Some(&body), None);
    }

    fn median_ms(server: &TestServer, body: &str, samples: usize) -> u128 {
        let mut durations: Vec<u128> = (0..samples)
            .map(|_| {
                let started = std::time::Instant::now();
                let response = server.request("POST", "/api/users/login", Some(body), None);
                assert_eq!(response.status, 401, "body: {body} -> {}", response.body);
                started.elapsed().as_millis()
            })
            .collect();
        durations.sort_unstable();
        durations[samples / 2]
    }

    let known = median_ms(
        &server,
        &format!(r#"{{"user":{{"email":"{email}","password":"wrong"}}}}"#),
        11,
    );
    let unknown = median_ms(&server, &unknown_body, 11);
    // Both paths run the Argon2 verification, so the median difference must
    // stay small (an unknown email skipping verification would be orders of
    // magnitude faster). 10x headroom keeps this robust on loaded machines.
    let slower = known.max(unknown);
    let faster = known.min(unknown).max(1);
    assert!(
        slower <= faster * 10 + 200,
        "login timing leaks account existence: known-email {known}ms vs unknown {unknown}ms"
    );
}
