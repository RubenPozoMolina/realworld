//! HTTP server: bounded worker pool, routing table, request limits,
//! security headers, JSON encoding, static frontend serving, graceful shutdown.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tiny_http::{Header, Method, Request, Response, Server};

use crate::api::AppState;
use crate::config::Config;
use crate::error::{AppError, Result};
use crate::static_assets::{AssetServer, ResolvedAsset};

/// A compiled route: method + path pattern with `:param` segments.
struct Route {
    method: MethodClass,
    segments: Vec<Segment>,
    handler: Handler,
}

type Handler = Arc<dyn Fn(&Context) -> Result<ApiResponse> + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MethodClass {
    Any,
    Get,
    Post,
    Put,
    Delete,
    Options,
}

impl std::fmt::Display for MethodClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MethodClass::Any => f.write_str("ANY"),
            MethodClass::Get => f.write_str("GET"),
            MethodClass::Post => f.write_str("POST"),
            MethodClass::Put => f.write_str("PUT"),
            MethodClass::Delete => f.write_str("DELETE"),
            MethodClass::Options => f.write_str("OPTIONS"),
        }
    }
}

impl MethodClass {
    fn from_method(method: &Method) -> Option<MethodClass> {
        match method {
            Method::Get | Method::Head => Some(MethodClass::Get),
            Method::Post => Some(MethodClass::Post),
            Method::Put => Some(MethodClass::Put),
            Method::Delete => Some(MethodClass::Delete),
            Method::Options => Some(MethodClass::Options),
            _ => None,
        }
    }
}

#[derive(Clone)]
enum Segment {
    Literal(String),
    Param,
}

/// The payload a handler returns; the server adds status, headers and encoding.
pub struct ApiResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    /// Extra headers (e.g. Retry-After on 429, Cache-Control on authenticated API).
    pub headers: Vec<(String, String)>,
}

impl ApiResponse {
    /// A successful JSON response.
    pub fn json(value: serde_json::Value) -> Self {
        ApiResponse {
            status: 200,
            content_type: "application/json; charset=utf-8",
            body: serde_json::to_vec(&value)
                .unwrap_or_else(|_| br#"{"errors":{"body":["internal error"]}}"#.to_vec()),
            headers: Vec::new(),
        }
    }

    /// A 204 No Content response for successful DELETE operations.
    pub fn no_content() -> Self {
        ApiResponse {
            status: 204,
            content_type: "application/json; charset=utf-8",
            body: Vec::new(),
            headers: Vec::new(),
        }
    }
}

/// Everything a handler may need about one request.
pub struct Context {
    pub state: Arc<AppState>,
    pub method: MethodClass,
    pub path: String,
    pub query: HashMap<String, String>,
    pub params: Vec<String>,
    pub headers: Vec<(String, String)>,
    pub client_ip: String,
    /// Parsed request body; present for endpoints accepting JSON payloads.
    pub body: Option<serde_json::Value>,
}

impl Context {
    /// Query parameter lookup.
    pub fn query_param(&self, name: &str) -> Option<&str> {
        self.query.get(name).map(String::as_str)
    }

    /// Header lookup (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Positional path parameter by index.
    pub fn param(&self, index: usize) -> Option<&str> {
        self.params.get(index).map(String::as_str)
    }
}

/// The HTTP server owning the listener, worker pool and routing table.
pub struct HttpServer {
    state: Arc<AppState>,
    config: Config,
    routes: Vec<Route>,
    assets: AssetServer,
    active_requests: AtomicUsize,
    shutdown: Arc<AtomicBool>,
}

impl HttpServer {
    pub fn new(state: Arc<AppState>, config: Config) -> Result<Self> {
        let assets = AssetServer::new(config.static_dir.clone())
            .map_err(|e| AppError::Internal(format!("static assets unavailable: {e}")))?;
        Ok(HttpServer {
            routes: build_routes(),
            state,
            config,
            assets,
            active_requests: AtomicUsize::new(0),
            shutdown: Arc::new(AtomicBool::new(false)),
        })
    }

    /// The bound address (useful in tests and logs).
    pub fn listen_address(&self) -> SocketAddr {
        self.config.listen_addr
    }

    /// Runs until SIGTERM/SIGINT, draining in-flight requests first.
    pub fn run(self) -> Result<()> {
        let server = Server::http(self.config.listen_addr).map_err(|e| {
            AppError::Internal(format!("cannot bind {}: {e}", self.config.listen_addr))
        })?;
        let addr = server
            .server_addr()
            .to_ip()
            .unwrap_or(self.config.listen_addr);
        log::info!(
            "listening on http://{addr} (workers={})",
            self.config.worker_threads
        );

        install_signal_handlers(Arc::clone(&self.shutdown));

        let shared = Arc::new(self);
        let shared_server = Arc::new(server);
        let mut workers = Vec::with_capacity(shared.config.worker_threads);
        for index in 0..shared.config.worker_threads {
            let shared = Arc::clone(&shared);
            let server = Arc::clone(&shared_server);
            match std::thread::Builder::new()
                .name(format!("worker-{index}"))
                .spawn(move || worker_loop(shared, server))
            {
                Ok(handle) => workers.push(handle),
                Err(e) => {
                    log::error!("cannot spawn worker {index}: {e}");
                }
            }
        }

        while !shared.shutdown.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(50));
        }
        log::info!("shutdown requested; draining in-flight requests");
        let drain_deadline = Instant::now() + Duration::from_secs(5);
        while shared.active_requests.load(Ordering::Acquire) > 0 && Instant::now() < drain_deadline
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        for handle in workers {
            let _ = handle.join();
        }
        log::info!("graceful shutdown complete");
        Ok(())
    }

    fn dispatch(&self, request: Request) -> Response<Cursor<Vec<u8>>> {
        let started = Instant::now();
        let client_ip = client_address(
            request.remote_addr(),
            self.config.trusted_proxy,
            request.headers(),
        );
        // build_context responds to the request itself; this only reacts to
        // delivery failures (client vanished), which there is nothing to send.
        if let Err(error) = self.build_context(&client_ip, request) {
            log::warn!("response delivery failed: {error}");
        }
        log::debug!(
            "request handled ({} active, {:?})",
            self.active_requests.load(Ordering::Acquire),
            started.elapsed()
        );
        Response::from_data(Vec::new())
    }

    fn build_context(&self, client_ip: &str, mut request: Request) -> Result<()> {
        // The tiny_http Request replies with an empty 500 when dropped, so the
        // request must be answered explicitly on every path, including errors.
        let response = self.dispatch_inner(client_ip, &mut request);
        request
            .respond(response)
            .map_err(|error| AppError::Internal(format!("cannot deliver response: {error}")))?;
        Ok(())
    }

    /// Routes one request to the matching handler, converting every failure
    /// into an error response instead of letting the request drop.
    fn dispatch_inner(&self, client_ip: &str, request: &mut Request) -> Response<Cursor<Vec<u8>>> {
        let raw_url = request.url().to_string();
        let (path, query) = split_url(&raw_url);

        let method = match MethodClass::from_method(request.method()) {
            Some(method) => method,
            None => return error_response(AppError::NotFound),
        };

        // CORS: disabled by default. Only when the deployment explicitly lists
        // origins in CORS_ALLOWED_ORIGINS do responses for those origins carry
        // Access-Control-* headers; a preflight (OPTIONS) request is answered
        // with 204 without ever reaching the routing table.
        let cors = self.cors_policy_for(request);
        if cors.preflight {
            return self.cors_preflight_response(cors);
        }

        // Static frontend: only safe methods, no rate limiting, no JSON body.
        if !path.starts_with("/api/") {
            if !matches!(method, MethodClass::Get) {
                return error_response(AppError::NotFound);
            }
            let mut response = match self.assets.resolve(&path) {
                ResolvedAsset::Found {
                    body,
                    content_type,
                    cacheable,
                    etag,
                    ..
                } => {
                    let mut response = Response::from_data(body).with_status_code(200);
                    response =
                        response.with_header(header("Content-Type", content_type.to_string()));
                    response = response.with_header(header("ETag", etag));
                    if cacheable {
                        response = response.with_header(header(
                            "Cache-Control",
                            "public, max-age=3600".to_string(),
                        ));
                    }
                    response
                }
                ResolvedAsset::NotFound => error_response(AppError::NotFound),
            };
            for (name, value) in security_headers(200, false) {
                response = response.with_header(header(name, value));
            }
            response = append_cors_headers(response, &cors);
            return response;
        }

        // Enforce the body limit before anything else, even before
        // authentication: an oversized request must never be parsed.
        let max_body = body_limit_for(&path);
        if let Some(length) = request.body_length() {
            if length > max_body {
                return error_response(AppError::PayloadTooLarge);
            }
        }

        let headers: Vec<(String, String)> = request
            .headers()
            .iter()
            .map(|header| {
                (
                    header.field.as_str().to_string(),
                    header.value.as_str().to_string(),
                )
            })
            .collect();

        // Rate limiting for API endpoints; stricter buckets for auth endpoints.
        let auth_endpoint = matches!(method, MethodClass::Post)
            && (path == "/api/users" || path == "/api/users/login");
        if let Err(error) = self.state.limiter.consume(client_ip, auth_endpoint) {
            return error_response(error);
        }

        let bodyless = request.body_length().unwrap_or(0) == 0;
        if !bodyless {
            if let Some(length) = request.body_length() {
                if length > max_body {
                    return error_response(AppError::PayloadTooLarge);
                }
            }
            let content_type = headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
                .map(|(_, value)| value.clone())
                .unwrap_or_default();
            if !content_type
                .to_ascii_lowercase()
                .starts_with("application/json")
            {
                return error_response(AppError::Validation(vec![(
                    "body".into(),
                    "content type must be application/json".into(),
                )]));
            }
        }

        let body = if bodyless {
            None
        } else {
            match read_json_body(request, max_body) {
                Ok(value) => Some(value),
                Err(error) => return error_response(error),
            }
        };

        let context = Context {
            state: Arc::clone(&self.state),
            method,
            path,
            query,
            params: Vec::new(),
            headers,
            client_ip: client_ip.to_string(),
            body,
        };
        match self.route(&context) {
            Ok(api) => {
                let response = api_response(&context, api);
                append_cors_headers(response, &cors)
            }
            Err(error) => {
                if error.status() >= 500 {
                    log::warn!("{} {} -> 500 ({error})", context.method, context.path);
                }
                append_cors_headers(error_response(error), &cors)
            }
        }
    }

    fn route(&self, context: &Context) -> Result<ApiResponse> {
        if context.path.starts_with("/api/") {
            let segments: Vec<Segment> = context
                .path
                .split('/')
                .filter(|segment| !segment.is_empty())
                .map(|segment| Segment::Literal(segment.to_string()))
                .collect();
            for route in &self.routes {
                if route.method != MethodClass::Any && route.method != context.method {
                    continue;
                }
                if let Some(params) = match_segments(&route.segments, &segments) {
                    let routed = Context {
                        state: Arc::clone(&context.state),
                        method: context.method,
                        path: context.path.clone(),
                        query: context.query.clone(),
                        params,
                        headers: context.headers.clone(),
                        client_ip: context.client_ip.clone(),
                        body: context.body.clone(),
                    };
                    return (route.handler)(&routed);
                }
            }
            return Err(AppError::NotFound);
        }
        Err(AppError::NotFound)
    }
}

/// Worker main loop: pulls requests from the shared tiny_http queue until
/// shutdown is requested. A handler failure never panics: `dispatch` converts
/// every error into an error response, and any unexpected panic is caught by
/// the process-wide panic hook plus the worker's catch_unwind guard below.
fn worker_loop(shared: Arc<HttpServer>, server: Arc<Server>) {
    while !shared.shutdown.load(Ordering::Acquire) {
        match server.recv_timeout(Duration::from_millis(100)) {
            Ok(Some(request)) => {
                shared.active_requests.fetch_add(1, Ordering::AcqRel);
                let response = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    shared.dispatch(request)
                }));
                match response {
                    Ok(_) => {}
                    Err(_) => {
                        log::error!(
                            "handler panicked; dropping the connection without leaking internals"
                        );
                    }
                }
                shared.active_requests.fetch_sub(1, Ordering::AcqRel);
            }
            Ok(None) => continue,
            Err(error) => {
                if shared.shutdown.load(Ordering::Acquire) {
                    break;
                }
                log::debug!("worker receive error: {error}");
            }
        }
    }
}

/// Builds the complete routing table.
fn build_routes() -> Vec<Route> {
    use crate::api;
    vec![
        route(MethodClass::Any, "/api/health", api::health),
        route(MethodClass::Get, "/api/tags", api::tags),
        route(MethodClass::Get, "/api/articles/feed", api::feed),
        route(MethodClass::Get, "/api/articles", api::list_articles),
        route(MethodClass::Post, "/api/articles", api::create_article),
        route(MethodClass::Get, "/api/articles/:slug", api::get_article),
        route(MethodClass::Put, "/api/articles/:slug", api::update_article),
        route(
            MethodClass::Delete,
            "/api/articles/:slug",
            api::delete_article,
        ),
        route(
            MethodClass::Get,
            "/api/articles/:slug/comments",
            api::list_comments,
        ),
        route(
            MethodClass::Post,
            "/api/articles/:slug/comments",
            api::create_comment,
        ),
        route(
            MethodClass::Delete,
            "/api/articles/:slug/comments/:id",
            api::delete_comment,
        ),
        route(
            MethodClass::Post,
            "/api/articles/:slug/favorite",
            api::favorite,
        ),
        route(
            MethodClass::Delete,
            "/api/articles/:slug/favorite",
            api::unfavorite,
        ),
        route(MethodClass::Post, "/api/users/login", api::login),
        route(MethodClass::Post, "/api/users", api::register),
        route(MethodClass::Get, "/api/user", api::current_user),
        route(MethodClass::Put, "/api/user", api::update_user),
        route(
            MethodClass::Get,
            "/api/profiles/:username",
            api::get_profile,
        ),
        route(
            MethodClass::Post,
            "/api/profiles/:username/follow",
            api::follow,
        ),
        route(
            MethodClass::Delete,
            "/api/profiles/:username/follow",
            api::unfollow,
        ),
    ]
}

fn route(
    method: MethodClass,
    pattern: &str,
    handler: impl Fn(&Context) -> Result<ApiResponse> + Send + Sync + 'static,
) -> Route {
    let segments: Vec<Segment> = pattern
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            if segment == ":slug" || segment == ":id" || segment == ":username" {
                Segment::Param
            } else {
                Segment::Literal(segment.to_string())
            }
        })
        .collect();
    Route {
        method,
        segments,
        handler: Arc::new(handler),
    }
}

fn match_segments(pattern: &[Segment], path: &[Segment]) -> Option<Vec<String>> {
    if pattern.len() != path.len() {
        return None;
    }
    let mut params = Vec::with_capacity(pattern.len());
    for (expected, actual) in pattern.iter().zip(path.iter()) {
        match (expected, actual) {
            (Segment::Literal(expected), Segment::Literal(actual)) if expected != actual => {
                return None
            }
            (Segment::Param, Segment::Literal(actual)) => params.push(actual.clone()),
            _ => {}
        }
    }
    Some(params)
}

/// Reads and parses the JSON request body with a hard byte cap.
fn read_json_body(request: &mut Request, max_body: usize) -> Result<serde_json::Value> {
    let mut buffer = Vec::new();
    let mut reader = request.as_reader();
    let read = (&mut reader)
        .take(max_body as u64 + 1)
        .read_to_end(&mut buffer)
        .map_err(|_| AppError::PayloadTooLarge)?;
    if read > max_body {
        return Err(AppError::PayloadTooLarge);
    }
    let text = String::from_utf8_lossy(&buffer);
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| AppError::Validation(vec![("body".into(), "is not valid JSON".into())]))?;
    Ok(value)
}

/// Splits "path?query" into the decoded path and query parameters.
fn split_url(url: &str) -> (String, HashMap<String, String>) {
    let decoded = percent_decode(url);
    match decoded.split_once('?') {
        Some((path, query_string)) => {
            let mut query = HashMap::new();
            for pair in query_string.split('&') {
                if pair.is_empty() {
                    continue;
                }
                let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                query
                    .entry(percent_decode(key))
                    .or_insert_with(|| percent_decode(value));
            }
            (path.to_string(), query)
        }
        None => (decoded, HashMap::new()),
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                output.push(byte);
                index += 3;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn body_limit_for(path: &str) -> usize {
    if path == "/api/articles" || path.starts_with("/api/articles/") {
        crate::config::MAX_BODY_JSON
    } else {
        crate::config::MAX_BODY_SMALL
    }
}

/// Client address for rate limiting: X-Forwarded-For only when a trusted
/// proxy is configured, otherwise the socket peer address.
fn client_address(remote: Option<&SocketAddr>, trusted_proxy: bool, headers: &[Header]) -> String {
    if trusted_proxy {
        for header in headers {
            let field: String = header.field.as_str().to_string();
            if field.eq_ignore_ascii_case("x-forwarded-for") {
                if let Some(first) = header.value.as_str().split(',').next() {
                    let trimmed = first.trim();
                    if !trimmed.is_empty() {
                        return trimmed.to_string();
                    }
                }
            }
        }
    }
    remote
        .map(|addr| addr.ip().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

/// The effective CORS policy for one request: whether the request Origin is
/// on the configured allowlist, and whether it is a preflight OPTIONS call.
#[derive(Clone)]
struct CorsPolicy {
    allowed: bool,
    origin: Option<String>,
    preflight: bool,
}

impl HttpServer {
    /// Computes the CORS policy for a request. Disabled unless
    /// CORS_ALLOWED_ORIGINS names the request Origin exactly (never `*`):
    /// a same-origin deployment leaves the list empty and no Access-Control
    /// header is ever emitted.
    fn cors_policy_for(&self, request: &Request) -> CorsPolicy {
        let origin = request
            .headers()
            .iter()
            .find(|header| {
                let field: String = header.field.as_str().to_string();
                field.eq_ignore_ascii_case("origin")
            })
            .map(|header| header.value.as_str().to_string());
        let allowed = match origin {
            Some(ref origin) => self
                .config
                .cors_allowed_origins
                .iter()
                .any(|allowed| allowed == origin),
            None => false,
        };
        let preflight = allowed && matches!(request.method(), Method::Options);
        CorsPolicy {
            allowed,
            origin,
            preflight,
        }
    }

    /// Answers a preflight OPTIONS request with 204 and the CORS headers.
    fn cors_preflight_response(&self, cors: CorsPolicy) -> Response<Cursor<Vec<u8>>> {
        let mut response = Response::from_data(Vec::new()).with_status_code(204);
        for (name, value) in security_headers(204, false) {
            response = response.with_header(header(name, value));
        }
        response = append_cors_headers(response, &cors);
        response
    }
}

/// Appends the Access-Control-* headers for an allowed Origin. The value is
/// echoed back verbatim (no wildcard), and Vary: Origin keeps shared caches
/// from mixing responses for different origins.
fn append_cors_headers(
    response: Response<Cursor<Vec<u8>>>,
    cors: &CorsPolicy,
) -> Response<Cursor<Vec<u8>>> {
    if !cors.allowed {
        return response;
    }
    let origin = cors.origin.clone().unwrap_or_default();
    let mut response = response.with_header(header("Access-Control-Allow-Origin", origin));
    response = response.with_header(header("Vary", "Origin".to_string()));
    response = response.with_header(header(
        "Access-Control-Allow-Methods",
        "GET, POST, PUT, DELETE, OPTIONS".to_string(),
    ));
    response = response.with_header(header(
        "Access-Control-Allow-Headers",
        "Content-Type, Authorization".to_string(),
    ));
    response = response.with_header(header("Access-Control-Max-Age", "600".to_string()));
    response
}

fn install_signal_handlers(shutdown: Arc<AtomicBool>) {
    // ctrlc allows only one handler per process; test binaries start several
    // servers, so a duplicate-registration error is expected and harmless.
    if let Err(error) = ctrlc::set_handler(move || {
        shutdown.store(true, Ordering::Release);
    }) {
        log::debug!("no signal handler installed: {error}");
    }
}

// ---------------------------------------------------------------------------
// Response construction: security headers on every response, ETag/304,
// gzip for static assets, no-store for authenticated API responses.
// ---------------------------------------------------------------------------

fn error_response(error: AppError) -> Response<Cursor<Vec<u8>>> {
    let status = error.status();
    let body = error.body();
    let mut response =
        Response::from_data(serde_json::to_vec(&body).unwrap_or_default()).with_status_code(status);
    for (name, value) in security_headers(status, false) {
        response = response.with_header(header(name, value));
    }
    if let Some(seconds) = error.retry_after_seconds() {
        response = response.with_header(header("Retry-After", seconds.to_string()));
    }
    response
}

fn api_response(context: &Context, api: ApiResponse) -> Response<Cursor<Vec<u8>>> {
    let authenticated = context.header("authorization").is_some();
    let mut response = Response::from_data(api.body).with_status_code(api.status);
    response = response.with_header(header("Content-Type", api.content_type.to_string()));
    for (name, value) in security_headers(api.status, authenticated) {
        response = response.with_header(header(name, value));
    }
    for (name, value) in api.headers {
        response = response.with_header(header(&name, value.to_string()));
    }
    response
}

fn header(name: &str, value: String) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap_or_else(|_| {
        Header::from_bytes(b"X-Error", b"header-sanitized").expect("static header")
    })
}

/// The full security header set required on every response.
fn security_headers(status: u16, authenticated: bool) -> Vec<(&'static str, String)> {
    let mut headers = vec![
        (
            "Content-Security-Policy",
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' https: data:; connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'".to_string(),
        ),
        ("X-Content-Type-Options", "nosniff".to_string()),
        ("Referrer-Policy", "no-referrer".to_string()),
        (
            "Permissions-Policy",
            // NOTE: no "interest-cohort=()" entry here — browsers reject the
            // Permissions-Policy header entirely when it names an
            // unrecognised feature (Chrome warns and drops the whole
            // header). Only list features that are still standardised.
            "geolocation=(), microphone=(), camera=(), payment=(), usb=()".to_string(),
        ),
        ("Cross-Origin-Opener-Policy", "same-origin".to_string()),
        ("Cross-Origin-Resource-Policy", "same-origin".to_string()),
    ];
    if authenticated {
        headers.push(("Cache-Control", "no-store".to_string()));
    }
    let _ = status;
    headers
}
