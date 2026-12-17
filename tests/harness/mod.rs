// Shared by the integration test binaries (api_spec, security, perf);
// dead_code is allowed because not every binary uses every helper.
#![allow(dead_code)]
//! Integration test harness: spawns the real HTTP server on an ephemeral
//! port with a temporary SQLite database and exposes a tiny blocking HTTP
//! client used by the spec/security/perf test files.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use realworld::api::AppState;
use realworld::db::Database;
use realworld::ratelimit::RateLimiter;
use realworld::server::HttpServer;

/// A parsed HTTP response.
pub struct Response {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: String,
}

impl Response {
    /// Parses the body as JSON.
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|e| panic!("response body is not valid JSON: {e}\nbody: {}", self.body))
    }
}

/// A running server plus its base URL.
pub struct TestServer {
    pub base_url: String,
    database_path: String,
    _handle: Option<std::thread::JoinHandle<()>>,
}

impl TestServer {
    /// The `host:port` the server listens on, for raw-socket tests.
    pub fn address(&self) -> String {
        self.base_url["http://".len()..].to_string()
    }

    /// The filesystem path of the SQLite database backing the server, so
    /// tests can seed bulk data directly.
    pub fn database_path(&self) -> String {
        self.database_path.clone()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.database_path);
    }
}

impl TestServer {
    /// Starts the server on a random port with a fresh, seeded database.
    pub fn start() -> Self {
        let mut config = realworld::config::Config::for_tests();
        config.seed = true;
        Self::with_config(config)
    }

    /// Starts the server with a caller-provided configuration (still on a
    /// random port and a fresh database), for tests that need non-default
    /// limits such as rate limiting or CORS.
    pub fn with_config(mut config: realworld::config::Config) -> Self {
        init_logging();
        // Unconditional test-harness defaults first, so a caller-provided
        // config (small rate limits, CORS origins, ...) is respected.
        if config.rate_limit_per_minute == 0 {
            config.rate_limit_per_minute = 1_000_000;
        }
        if config.auth_rate_limit_per_minute == 0 {
            config.auth_rate_limit_per_minute = 1_000_000;
        }
        if config.lockout_threshold == 0 {
            config.lockout_threshold = 1_000_000;
        }
        if config.lockout_seconds == 0 {
            config.lockout_seconds = 1;
        }
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);

        let database_path = std::env::temp_dir()
            .join(format!("realworld-it-{}-{}.db", std::process::id(), port))
            .display()
            .to_string();
        config.database_path = database_path.clone();
        config.listen_addr = format!("127.0.0.1:{port}").parse().unwrap();
        config.worker_threads = 2;
        config.read_pool_size = 2;
        let database = Arc::new(
            Database::open_with_pool(&config.database_path, config.read_pool_size).unwrap(),
        );
        {
            let writer = database.writer().unwrap();
            realworld::db::migrate(&writer).unwrap();
        }
        realworld::seed::seed_if_empty(&database).unwrap();

        let state = Arc::new(AppState {
            config: Arc::new(config.clone()),
            db: database,
            limiter: Arc::new(RateLimiter::new(config.clone())),
        });
        let database_path = config.database_path.clone();
        let server = HttpServer::new(state, config).unwrap();
        let handle = std::thread::spawn(move || {
            let _ = server.run();
        });
        wait_ready(&format!("http://127.0.0.1:{port}"));
        TestServer {
            base_url: format!("http://127.0.0.1:{port}"),
            database_path,
            _handle: Some(handle),
        }
    }

    /// Performs an HTTP/1.1 request; a body is always sent, so tests that
    /// mutate state never trip the JSON content-type gate (DELETE included).
    pub fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
        token: Option<&str>,
    ) -> Response {
        self.request_with_headers(method, path, body, token, &[])
    }

    /// Performs an HTTP/1.1 request with extra request headers (e.g. Origin).
    pub fn request_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
        token: Option<&str>,
        extra_headers: &[(&str, &str)],
    ) -> Response {
        let mut stream = TcpStream::connect(&self.base_url["http://".len()..]).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .unwrap();

        let mut request =
            format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
        for (name, value) in extra_headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        if let Some(token) = token {
            request.push_str(&format!("Authorization: Token {token}\r\n"));
        }
        let body = body.unwrap_or("");
        request.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ));
        stream.write_all(request.as_bytes()).unwrap();
        stream.flush().unwrap();
        stream.set_nonblocking(false).unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());

        let mut status_line = String::new();
        reader.read_line(&mut status_line).unwrap();
        let status = parse_status(status_line.trim_end());
        let mut headers = HashMap::new();
        loop {
            let mut line = String::new();
            let read = reader.read_line(&mut line).unwrap();
            if read == 0 || line == "\r\n" || line == "\n" {
                break;
            }
            if let Some((name, value)) = line.trim_end().split_once(':') {
                headers.insert(name.trim().to_lowercase(), value.trim().to_string());
            }
        }
        let mut body_out = String::new();
        std::io::Read::read_to_string(&mut reader, &mut body_out).unwrap();
        Response {
            status,
            headers,
            body: body_out,
        }
    }
}

fn parse_status(line: &str) -> u16 {
    line.split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

fn wait_ready(base_url: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if std::net::TcpStream::connect(&base_url["http://".len()..]).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("server did not become ready at {base_url}");
}

/// Initializes the logging facilities once per process so integration tests
/// can see server logs when RUST_LOG is set.
fn init_logging() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
            .format_timestamp_millis()
            .init();
    });
}
